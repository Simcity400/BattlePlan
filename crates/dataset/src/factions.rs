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

pub const DETAIL: &str = "wars:faction";
pub const RESOURCE_POOL: &str = "resources";

pub const GOAL: ColumnSpec = ColumnSpec::new(NAME.key, CellKind::Text, "The goal's name, as its definition in the recording's content gives it; a goal the content does not define, or whose name its definition cannot give, is not named, with why, and never shown by its token").label("Goal");
pub const PROGRESS: ColumnSpec = ColumnSpec::new("progress", CellKind::Value, "How far the held goal has come, in percent; the recording holds thousandths of a percent. A goal in the faction's completed or cancelled lists, or one with no progress measure, has none").label("Progress").unit("%").decimals(3);
pub const STATE: ColumnSpec = ColumnSpec::new("state", CellKind::Text, "The goal's state: in progress, completing, cancelling, completed or cancelled").label("State");
pub const TERM: ColumnSpec = ColumnSpec::new("term", CellKind::Text, "The goal's term category (short, medium or long term), localised when the recording's content names it").label("Term");
pub const DESCRIPTION: ColumnSpec = ColumnSpec::new("description", CellKind::Text, "The goal's description from the recording's content, or why it is unavailable").label("Description");

pub static FACTION_GOALS: Descriptor = Descriptor {
    name: "wars.faction-goals",
    version: 1,
    title: "Faction goals",
    shape: Shape::Table,
    key: "faction#id/held#n for the faction's n-th held goal, faction#id/completed#n and faction#id/cancelled#n for the n-th goal of its completed and cancelled lists, and faction#id/manifest for the goal the faction holds as its manifest (not applicable where it holds none); one set of rows for every faction the recording holds goals or a goal status for at the hour",
    columns: &[FACTION, GOAL, PROGRESS, STATE, ART, TERM, DESCRIPTION],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A goal whose token the recording does not spell is not named, with why; a goal state this app does not know is not recorded, naming it; the hour is refused, naming why, while FactionGoalEntries is not complete; while FactionGoalStatus is not complete, or a faction's manifest is not recorded, its manifest row is not recorded, naming why",
};

pub const POOL: ColumnSpec = ColumnSpec::new("pool", CellKind::Text, "Which pool the row belongs to: manpower (the manpower pool's total row and one row per contribution), resources (one row per pooled resource), research (the research pool's scientist base row and one row per sharing member) or doctrine (one row per shared doctrine)");
pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower in persons: on a member's row what it contributes to the pool, on the pool's total row the sum of every contribution, or why there is no pool (not unlocked, or whether it was unlocked not recorded)").label("Manpower Contributed").unit("Manpower");
pub const AMOUNT: ColumnSpec = ColumnSpec::new("amount", CellKind::Value, "The amount of the resource the faction pools, or the research pool's scientist base (or per-pool refusal on status rows); the recording holds hundred-thousandths").label("Pooled").decimals(5);

pub static FACTION_POOLS: Descriptor = Descriptor {
    name: "wars.faction-pools",
    version: 1,
    title: "Faction pooled strength",
    shape: Shape::Table,
    key: "faction#id/manpower for a faction's manpower pool, faction#id/manpower#n for its n-th contribution, faction#id/resource#n for the resource in its n-th slot, faction#id/research for a faction's research pool, faction#id/research#n for its n-th sharing member, faction#id/doctrine#n for its n-th shared doctrine; pool/manpower, pool/resources, pool/unlocks, pool/research and pool/doctrine carry per-pool refusals when their table is not complete",
    columns: &[FACTION, POOL, NAME, PAINT, ART, TAG, MANPOWER, AMOUNT],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Each pool (manpower, resources, research, doctrine) is read independently: while a pool's own table is not complete, its pool/* status row carries the refusal while complete pools still show; a contributor, resource or doctrine the recording cannot name (or whose name holds an unexpanded scripted expression) is not recorded with why",
};
