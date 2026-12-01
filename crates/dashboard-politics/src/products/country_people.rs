use replay_data::rows::{CountryLinkRow, Recorded, TableId, tables};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, PartialEq)]
pub struct PeopleExile {
    pub tag: Option<String>,
    pub host: Option<String>,
    pub legitimacy: Option<String>,
    pub manpower: Option<i32>,
    pub cap: Option<i32>,
    pub leaders: Option<i32>,
    pub deployed_air: Option<i32>,
    pub read_hour: Option<i32>,
}

fn scalar<T: Copy>(value: &Recorded<Option<T>>) -> Option<T> {
    value.require("people operand").ok().copied().flatten()
}

fn recorded<T: Copy>(value: &Recorded<T>) -> Option<T> {
    value.require("people operand").ok().copied()
}

pub use game_model::elections::{election_date, next_election};

pub fn next_election_date(row: &replay_data::rows::PoliticsRow) -> Option<i32> {
    next_election(row.last_election, recorded(&row.election_interval), recorded(&row.next_election_cache))
}

pub(crate) struct Links<'a> {
    links: &'a [CountryLinkRow],
    tags: BTreeMap<u32, &'a [u8]>,
}

impl<'a> Links<'a> {
    pub(crate) fn new(frame: &'a DecodedFrame) -> io::Result<Self> {
        let countries = frame.complete::<tables::Countries>()?;
        let links = frame.complete::<tables::CountryLinks>()?;
        Ok(Self { links, tags: countries.iter().map(|row| (row.canonical_slot, row.tag.as_slice())).collect() })
    }

    pub(crate) fn slot(&self, raw: u32) -> Option<u32> {
        link_slot(self.links, raw)
    }

    pub(crate) fn slot_tag(&self, slot: u32) -> Option<String> {
        self.tags.get(&slot).and_then(|tag| std::str::from_utf8(tag).ok()).filter(|tag| !tag.is_empty()).map(str::to_owned)
    }

    pub(crate) fn tag(&self, raw: u32) -> Option<String> {
        self.slot_tag(self.slot(raw)?)
    }
}

fn link_slot(links: &[CountryLinkRow], raw: u32) -> Option<u32> {
    links.binary_search_by_key(&raw, |link| link.id).ok().map(|at| links[at].canonical_slot)
}

pub const EXILE_TABLES: [TableId; 5] = [TableId::Countries, TableId::CountryLinks, TableId::CountryStabilityInputs, TableId::SliceReads, TableId::CountryDeployedManpower];

pub struct ExileAt {
    pub country: u32,
    pub slot: Option<u32>,
    pub exile: PeopleExile,
}

pub fn exile_rows(frame: &DecodedFrame, include: impl Fn(u32, u32) -> bool) -> (Vec<ExileAt>, [u32; 5]) {
    let mut refusals = [0_u32; 5];
    let mut out = Vec::new();
    let Ok(rows) = frame.complete::<tables::CountryStabilityInputs>() else {
        return (out, refusals);
    };
    let links = frame.complete::<tables::CountryLinks>().ok();
    let slot = |raw: u32| links.and_then(|links| link_slot(links, raw));
    let names = Links::new(frame).ok();
    let tag = |raw: u32| names.as_ref().and_then(|names| names.tag(raw));
    let deployed = frame.complete::<tables::CountryDeployedManpower>().ok();
    let reads = frame.complete::<tables::SliceReads>().ok();
    for row in rows {
        if scalar(&row.exile_host).is_none() {
            refusals[0] += 1;
        }
        let Some(host) = scalar(&row.exile_host).filter(|host| *host > 0) else { continue };
        if !include(row.country, host as u32) {
            continue;
        }
        for (index, available) in [
            scalar(&row.exile_legitimacy).is_some(),
            scalar(&row.exile_manpower).is_some(),
            scalar(&row.exile_manpower_cap).is_some(),
            scalar(&row.exile_leaders).is_some(),
        ]
        .into_iter()
        .enumerate()
        {
            if !available {
                refusals[index + 1] += 1;
            }
        }
        let deployed_air = slot(row.country).and_then(|slot| {
            let rows = deployed?;
            let at = rows.binary_search_by_key(&slot, |row| row.slot).ok()?;
            recorded(&rows[at].exile_air)
        });
        out.push(ExileAt { country: row.country, slot: slot(row.country), exile: PeopleExile {
            tag: tag(row.country),
            host: tag(host as u32),
            legitimacy: scalar(&row.exile_legitimacy).map(|value| value.to_string()),
            manpower: scalar(&row.exile_manpower),
            cap: scalar(&row.exile_manpower_cap),
            leaders: scalar(&row.exile_leaders),
            deployed_air,
            read_hour: reads.and_then(|reads| replay_data::sliced::read_hour(reads, TableId::CountryStabilityInputs, row.country)),
        } });
    }
    (out, refusals)
}

#[cfg(test)]
mod tests;
