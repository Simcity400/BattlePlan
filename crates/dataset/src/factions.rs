use crate::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};

pub const FACTION: ColumnSpec = ColumnSpec::new("faction", CellKind::Text, "The key of the faction the country belongs to at the hour (faction#id, the recorded faction's id); the faction datasets file each faction's rows under this key");
pub const FACTION_NAME: ColumnSpec = ColumnSpec::new("faction-name", CellKind::Text, "The faction's name: the name the game stored for it, or else the name its template in the recording's content gives; a faction neither names is shown by its recorded id, marked as not named, with why").label("Faction");

pub static FACTIONS: Descriptor = Descriptor {
    name: "wars.factions",
    version: 2,
    title: "Faction members",
    shape: Shape::Table,
    key: "The member country's TAG#slot; one row for every country a faction holds at the hour",
    columns: &[NAME, PAINT, ART, TAG, FACTION, FACTION_NAME],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A member whose country link or holder the recording does not give is not shown and is counted, and the table says so; the hour is refused, naming why, while FactionMembers, CountryLinks or Factions is not complete or who holds each tag is not known",
};
