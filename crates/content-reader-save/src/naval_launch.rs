
use std::io;

use content_reader_parser::parser::{Item, Operator, Value};

use super::{block, integer, invalid};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountryNavalLaunchOccurrence {
    pub ordinal: usize,
    pub tag: Vec<u8>,
    pub naval_bases: Option<Vec<NavalBaseOccurrence>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalBaseOccurrence {
    pub province: i32,
    pub countries: Vec<Vec<u8>>,
}

impl From<i32> for NavalBaseOccurrence {
    fn from(province: i32) -> Self {
        Self {
            province,
            countries: Vec::new(),
        }
    }
}

fn singleton<'a>(items: &'a [Item], key: &[u8]) -> io::Result<Option<&'a Value>> {
    let mut found = None;
    for item in items.iter().filter(|item| item.key.as_deref() == Some(key)) {
        if item.key_quoted || item.operator != Operator::Equals {
            return Err(invalid(
                "naval launch singleton is not an unquoted save assignment",
            ));
        }
        if found.replace(&item.value).is_some() {
            return Err(invalid(format!(
                "duplicate naval launch save field {}",
                String::from_utf8_lossy(key)
            )));
        }
    }
    Ok(found)
}

pub fn parse_country_occurrences(
    countries: &[Item],
) -> io::Result<Vec<CountryNavalLaunchOccurrence>> {
    countries
        .iter()
        .enumerate()
        .map(|(ordinal, country)| {
            if country.operator != Operator::Equals {
                return Err(invalid("country emission has a non-equality operator"));
            }
            let tag = country
                .key
                .as_deref()
                .filter(|tag| !tag.is_empty())
                .ok_or_else(|| invalid("country emission has no tag"))?;
            let fields = block(&country.value)?;
            let naval_bases = singleton(fields, b"strategic_navy")?
                .map(|navy| {
                    let navy = block(navy)?;
                    let Some(bases) = singleton(navy, b"naval_base")? else {
                        return Ok(Vec::new());
                    };
                    block(bases)?
                        .iter()
                        .map(|base| {
                            if base.key_quoted || base.operator != Operator::Equals {
                                return Err(invalid(
                                    "naval base key is not an unquoted signed integer assignment",
                                ));
                            }
                            let key = base
                                .key
                                .as_deref()
                                .ok_or_else(|| invalid("naval base has no signed key"))?;
                            let province = integer::<i32>(key)?;
                            let countries = block(&base.value)?
                                .iter()
                                .filter(|field| {
                                    field.key.as_deref() == Some(b"disabled_for_repairs")
                                })
                                .map(|field| {
                                    if field.key_quoted || field.operator != Operator::Equals {
                                        return Err(invalid(
                                            "naval base country is not an unquoted save assignment",
                                        ));
                                    }
                                    Ok(super::scalar(&field.value)?.to_vec())
                                })
                                .collect::<io::Result<Vec<_>>>()?;
                            Ok(NavalBaseOccurrence {
                                province,
                                countries,
                            })
                        })
                        .collect::<io::Result<Vec<_>>>()
                })
                .transpose()?;
            Ok(CountryNavalLaunchOccurrence {
                ordinal,
                tag: tag.to_vec(),
                naval_bases,
            })
        })
        .collect()
}
