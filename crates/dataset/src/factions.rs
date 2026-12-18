use crate::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};

pub const STRENGTH: &str = "wars.faction-strength";

pub fn key(faction: u64) -> String {
    format!("faction#{faction}")
}

pub const FACTION: ColumnSpec = ColumnSpec::new("faction", CellKind::Text, "The key of the faction the country belongs to at the hour (faction#id, the recorded faction's id); the faction datasets file each faction's rows under this key");
pub const FACTION_NAME: ColumnSpec = ColumnSpec::new("faction-name", CellKind::Text, "The faction's name: the name the game stored for it, or else the name its template in the recording's content gives; a faction neither names is shown by its recorded id, marked as not named, with why").label("Faction");

pub const FACTION_FLAG: ColumnSpec = ColumnSpec::new("faction-flag", CellKind::Art, "The flag of the faction's recorded leader at this hour, when known").label("Leader Flag");

pub static FACTIONS: Descriptor = Descriptor {
    name: "wars.factions",
    version: 1,
    title: "Faction members",
    shape: Shape::Table,
    key: "The member country's TAG#slot; one row for every country a faction holds at the hour",
    columns: &[NAME, PAINT, ART, TAG, FACTION, FACTION_NAME, FACTION_FLAG],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A member whose country link or holder the recording does not give is not shown and is counted, and the table says so; the hour is refused, naming why, while FactionMembers, CountryLinks or Factions is not complete or who holds each tag is not known",
};

pub static FACTION_HISTORY: Descriptor = Descriptor {
    name: "wars.faction-history",
    version: 2,
    title: "Faction membership history",
    shape: Shape::History,
    key: "Each member country's canonical holder slot as key, with the 64-bit recorded faction id as lane and id 1 while faction leader (ordinal 0) or 0 while member",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers while FactionMembers or CountryLinks is not complete, ends every run unseen and is a gap in the history; a member whose country link is not recorded at the hour has no run then",
};

pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "On a faction's historical name-run row (faction#id/at/n), the game hour the name was first seen; empty on the faction's latest-name row").label("Since");

pub static FACTION_NAMES: Descriptor = Descriptor {
    name: "wars.faction-names",
    version: 2,
    title: "Faction names",
    shape: Shape::Table,
    key: "faction#id for every faction seen since the branch began (holding its latest name even after dissolution), and faction#id/at/n for its n-th distinct historical name run",
    columns: &[NAME, FACTION, SINCE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A faction seen while Factions was complete keeps its latest name and every historical name run seen since the branch began; a faction whose name or template cannot be resolved is shown by its id, marked as not named, with why; hours where Factions is not complete keep previously known names unchanged",
};
