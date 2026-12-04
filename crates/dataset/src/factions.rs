use crate::descriptor::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Shape};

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

pub const FACTION: ColumnSpec = ColumnSpec::new("faction", CellKind::Text, "The key of the faction the country belongs to at the hour (faction#id, the recorded faction's id); the faction datasets file each faction's rows under this key");
pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "On a faction's historical name-run row (faction#id/at/n), the game hour the name was first seen; empty on the faction's latest-name row").label("Since");

pub static FACTION_NAMES: Descriptor = Descriptor {
    name: "wars.faction-names",
    version: 1,
    title: "Faction names",
    shape: Shape::Table,
    key: "faction#id for every faction seen since the branch began (holding its latest name even after dissolution), and faction#id/at/n for its n-th distinct historical name run",
    columns: &[NAME, FACTION, SINCE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A faction seen while Factions was complete keeps its latest name and every historical name run seen since the branch began; a faction whose name or template cannot be resolved is shown by its id, marked as not named, with why; hours where Factions is not complete keep previously known names unchanged",
};
