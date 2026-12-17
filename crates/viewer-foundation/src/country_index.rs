
use std::{collections::BTreeMap, io, sync::Arc};

use replay_data::{rows::TableId, rows::tables};
use replay_frame::frame::DecodedFrame;

use viewer_runtime::memo::Settled;
use super::tables::{core, rows};

pub const TABLES: &[TableId] = &[
    TableId::CountryLinks,
    TableId::Countries,
    TableId::CountryAppearance,
];

pub type FlagTags = (Result<String, String>, Result<String, String>);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CountryIndex {
    links: BTreeMap<u32, u32>,
    tags: BTreeMap<u32, String>,
    ids: BTreeMap<u32, u32>,
    flag_tags: BTreeMap<u32, FlagTags>,
}

impl CountryIndex {
    pub fn read(frame: &DecodedFrame) -> io::Result<Self> {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let links: BTreeMap<u32, u32> = core::<tables::CountryLinks>(frame)?
            .iter()
            .map(|link| (link.id, link.canonical_slot))
            .collect();
        let countries = core::<tables::Countries>(frame)?;
        let by_slot: BTreeMap<_, _> = countries
            .iter()
            .map(|country| (country.canonical_slot, country))
            .collect();
        let appearances: BTreeMap<_, _> = rows::<tables::CountryAppearance>(frame)?
            .rows()
            .iter()
            .map(|row| (row.country, row))
            .collect();
        let flag_tags = by_slot
            .iter()
            .filter_map(|(&slot, country)| {
                let row = appearances.get(&country.id)?;
                Some((
                    slot,
                    (
                        std::str::from_utf8(&row.cosmetic_tag)
                            .map(str::to_owned)
                            .map_err(|_| "country cosmetic tag is not UTF-8".into()),
                        content_reader_country_names::country_names::original_tag(country, row)
                            .map(str::to_owned),
                    ),
                ))
            })
            .collect();
        Ok(Self {
            tags: countries
                .iter()
                .map(|country| (country.canonical_slot, text(&country.tag)))
                .collect(),
            ids: countries
                .iter()
                .map(|country| (country.canonical_slot, country.id))
                .collect(),
            links,
            flag_tags,
        })
    }

    pub fn settled(memo: &Settled<Self>, frame: &DecodedFrame) -> io::Result<Arc<Self>> {
        for table in TABLES {
            let _ = &*frame.tables[table.index()];
        }
        memo.get_or_build(frame, Self::read)
    }

    pub fn memo() -> Settled<Self> {
        Settled::new(TABLES)
    }

    pub fn links(&self) -> &BTreeMap<u32, u32> {
        &self.links
    }

    pub fn slot(&self, link: u32) -> Option<u32> {
        self.links.get(&link).copied()
    }

    pub fn tags(&self) -> &BTreeMap<u32, String> {
        &self.tags
    }

    pub fn tag(&self, slot: u32) -> Option<&str> {
        self.tags.get(&slot).map(String::as_str)
    }

    pub fn ids(&self) -> &BTreeMap<u32, u32> {
        &self.ids
    }

    pub fn flag_tags(&self) -> &BTreeMap<u32, FlagTags> {
        &self.flag_tags
    }
}
