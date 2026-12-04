use crate::descriptor::{Cadence, Descriptor, Shape};

pub static FACTION_HISTORY: Descriptor = Descriptor {
    name: "wars.faction-history",
    version: 1,
    title: "Faction membership history",
    shape: Shape::History,
    key: "Each member country's canonical holder slot as key, with the 64-bit recorded faction id as lane and id 1 while faction leader (ordinal 0) or 0 while member",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers while FactionMembers or CountryLinks is not complete, ends every run unseen and is a gap in the history; a member whose country link is not recorded at the hour has no run then",
};
