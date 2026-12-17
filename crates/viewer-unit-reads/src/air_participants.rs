
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CountryRelations {
    pub reciprocal_donors: Vec<u32>,
    pub wartime_allies: Vec<u32>,
    pub enemies: Vec<u32>,
}

pub trait CountryVectors {
    fn vectors(&self, slot: u32) -> io::Result<CountryRelations>;
    fn donors(&self, slot: u32, donors: &mut Vec<u32>) -> io::Result<()>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AirParticipants {
    pub a: Vec<u32>,
    pub b: Vec<u32>,
}

fn canonical(raw: u32, links: &BTreeMap<u32, u32>) -> io::Result<u32> {
    if raw == 0 {
        return Ok(0);
    }
    links.get(&raw).copied().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("air participant country reference {raw} has no CountryLinks row"),
        )
    })
}

#[derive(Default)]
struct Roster {
    list: Vec<u32>,
    raws: BTreeSet<u32>,
    slots: BTreeSet<u32>,
}

fn append_unique(roster: &mut Roster, raw: u32, links: &BTreeMap<u32, u32>) -> io::Result<()> {
    let slot = canonical(raw, links)?;
    if roster.raws.contains(&raw) || (raw != 0 && roster.slots.contains(&slot)) {
        return Ok(());
    }
    roster.list.push(raw);
    roster.raws.insert(raw);
    if raw != 0 {
        roster.slots.insert(slot);
    }
    Ok(())
}

fn append_country_and_donors(
    list: &mut Roster,
    country: u32,
    relations: &impl CountryVectors,
    donors: &mut Vec<u32>,
    links: &BTreeMap<u32, u32>,
) -> io::Result<()> {
    append_unique(list, country, links)?;
    relations.donors(canonical(country, links)?, donors)?;
    for &donor in donors.iter() {
        append_unique(list, donor, links)?;
    }
    Ok(())
}

pub fn ordered_participants(
    ours: u32,
    relations: &impl CountryVectors,
    outgoing_volunteer_hosts: &[u32],
    links: &BTreeMap<u32, u32>,
) -> io::Result<AirParticipants> {
    let (mut a, mut b) = (Roster::default(), Roster::default());
    let mut donors = Vec::new();

    let own = relations.vectors(ours)?;
    for &donor in &own.reciprocal_donors {
        append_unique(&mut a, donor, links)?;
    }
    for &ally in &own.wartime_allies {
        append_country_and_donors(&mut a, ally, relations, &mut donors, links)?;
    }
    for &enemy in &own.enemies {
        append_country_and_donors(&mut b, enemy, relations, &mut donors, links)?;
    }

    for &host in outgoing_volunteer_hosts {
        append_unique(&mut a, host, links)?;
        let host_relations = relations.vectors(canonical(host, links)?)?;
        for &ally in &host_relations.wartime_allies {
            append_country_and_donors(&mut a, ally, relations, &mut donors, links)?;
        }
        for &enemy in &host_relations.enemies {
            append_country_and_donors(&mut b, enemy, relations, &mut donors, links)?;
        }
    }

    Ok(AirParticipants {
        a: a.list,
        b: b.list,
    })
}
