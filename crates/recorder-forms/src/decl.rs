use recording_format::Carry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Total,
    Log,
    Spans,
    Points,
    Counts,
}

#[derive(Clone, Copy, Debug)]
pub struct Decl {
    pub name: &'static str,
    pub shape: Shape,
    pub carry: Carry,
    pub display: &'static [&'static str],
    pub not_live: Option<&'static str>,
    pub walked: bool,
}

const fn decl(name: &'static str, shape: Shape, carry: Carry, display: &'static [&'static str]) -> Decl {
    Decl { name, shape, carry, display, not_live: None, walked: false }
}

const fn not_live(name: &'static str, shape: Shape, carry: Carry, why: &'static str) -> Decl {
    Decl { name, shape, carry, display: &[], not_live: Some(why), walked: false }
}

const fn walked(name: &'static str, shape: Shape, carry: Carry, why: &'static str) -> Decl {
    Decl { name, shape, carry, display: &[], not_live: Some(why), walked: true }
}

pub const NOT_LIVE_APM: &str = "Player actions are read from the recording's command packets when asked: the recorder keeps each packet as it arrives, often after the hour it describes was written, so it writes no form of them";
pub const NOT_LIVE_CLOCK: &str = "The campaign clock is read from the recording's command packets when asked: the recorder keeps each packet as it arrives, often after the hour it describes was written, so it writes no form of it";
pub const NOT_LIVE_FEED: &str = "The event feed is not written as the game runs: it names countries through who held each tag over the whole branch, indexed once when it is opened, including hours before this session and hours the recorder has not reached";

pub const DECLS: &[Decl] = &[
    decl("wars.casualty-totals", Shape::Points, Carry::None, &[]),
    decl("wars.casualty-pairs", Shape::Points, Carry::None, &[]),
    decl("wars.casualty-breakdown", Shape::Points, Carry::None, &[]),
    decl("wars.contributions", Shape::Points, Carry::None, &[]),
    decl("wars.faction-names", Shape::Log, Carry::None, &["faction-name"]),
    decl("wars.territory-transfers", Shape::Total, Carry::None, &[]),
    decl("wars.war-labels", Shape::Log, Carry::Union, &["label"]),
    decl("land.division-choices", Shape::Log, Carry::None, &["level-name"]),
    decl("land.leader-choices", Shape::Log, Carry::None, &[]),
    decl("land.leader-career", Shape::Points, Carry::None, &["rank"]),
    decl("land.leader-commands", Shape::Spans, Carry::None, &[]),
    decl("land.leader-command-names", Shape::Log, Carry::Union, &[]),
    decl("land.service-record", Shape::Log, Carry::None, &["title", "place"]),
    decl("intelligence.raids", Shape::Total, Carry::None, &[]),
    decl("air.aces", Shape::Points, Carry::Local, &["country", "aircraft", "killer"]),
    decl("air.bombing", Shape::Total, Carry::Local, &[]),
    decl("naval.losses", Shape::Points, Carry::Local, &[]),
    decl("naval.sunk-classes", Shape::Total, Carry::Local, &[]),
    walked("players.apm", Shape::Total, Carry::Local, NOT_LIVE_APM),
    walked("players.clock", Shape::Total, Carry::Local, NOT_LIVE_CLOCK),
    decl("politics.focus", Shape::Points, Carry::Local, &[]),
    decl("politics.idea-names", Shape::Log, Carry::Local, &["slot-name"]),
    decl("politics.active-ideas", Shape::Spans, Carry::Local, &["category", "slot", "description"]),
    decl("politics.power-spending", Shape::Total, Carry::Local, &[]),
    decl("production.losses", Shape::Total, Carry::Local, &[]),
    decl("production.repairs", Shape::Total, Carry::Local, &[]),
    decl("research.technologies", Shape::Log, Carry::Local, &[]),
    decl("research.projects", Shape::Points, Carry::Local, &[]),
    decl("research.project-names", Shape::Log, Carry::Local, &[]),
    decl("wars.faction-rules", Shape::Spans, Carry::Local, &[]),
    decl("wars.participants", Shape::Spans, Carry::None, &[]),
    decl("economy.market-ledger", Shape::Log, Carry::Concatenate, &["equipment"]),
    decl("intelligence.operations-log", Shape::Log, Carry::Concatenate, &["operation", "outcome"]),
    decl("intelligence.raid-log", Shape::Log, Carry::Concatenate, &["raid-type", "place"]),
    decl("land.battles-log", Shape::Log, Carry::None, &["place", "province"]),
    decl("land.battle-links", Shape::Log, Carry::Concatenate, &[]),
    decl("land.battle-details", Shape::Log, Carry::Concatenate, &["place", "terrain"]),
    decl("naval.battles-log", Shape::Log, Carry::Concatenate, &["battle"]),
    decl("naval.battle-links", Shape::Log, Carry::Concatenate, &[]),
    decl("naval.battle-details", Shape::Log, Carry::Concatenate, &["place"]),
    decl("naval.sinkings-log", Shape::Log, Carry::Concatenate, &["ship", "class", "sea_zone", "cause"]),
    not_live("politics.feed", Shape::Log, Carry::Concatenate, NOT_LIVE_FEED),
    decl("politics.decisions", Shape::Log, Carry::Concatenate, &["decision", "category", "place", "token"]),
    decl("politics.event-choices", Shape::Log, Carry::Concatenate, &["event", "option", "description", "letter", "token"]),
    decl("production.construction-log", Shape::Log, Carry::Concatenate, &["building", "place"]),
    decl("production.spending-months", Shape::Total, Carry::None, &[]),
    decl("world.threat-events", Shape::Log, Carry::Concatenate, &[]),
];

pub const STREAMS: &[Decl] = &[
    decl("diplomacy.autonomy", Shape::Total, Carry::Local, &[]),
    decl("economy.resource-series", Shape::Total, Carry::Local, &[]),
    decl("economy.fuel-branches", Shape::Total, Carry::Local, &[]),
    decl("land.losses-months", Shape::Total, Carry::Local, &[]),
    decl("politics.command-power", Shape::Total, Carry::Local, &[]),
    decl("production.produced", Shape::Total, Carry::Local, &[]),
    decl("wars.occupiers", Shape::Total, Carry::Local, &[]),
    decl("wars.faction-strength", Shape::Total, Carry::Local, &[]),
    decl("wars.occupation-reserve", Shape::Total, Carry::Local, &[]),
    decl("world.tension", Shape::Total, Carry::Local, &[]),
    decl("diplomacy.subjects", Shape::Spans, Carry::Local, &[]),
    decl("diplomacy.civil-wars", Shape::Spans, Carry::Local, &[]),
    decl("diplomacy.pacts", Shape::Spans, Carry::Local, &[]),
    decl("wars.faction-history", Shape::Spans, Carry::Local, &[]),
    decl("politics.ideas", Shape::Spans, Carry::Local, &[]),
    decl("research.history", Shape::Spans, Carry::Local, &[]),
    decl("research.project-history", Shape::Spans, Carry::Local, &[]),
    decl("diplomacy.peace-log", Shape::Log, Carry::Concatenate, &["winner", "loser", "terms"]),
    decl("land.division-log", Shape::Counts, Carry::Local, &[]),
];

pub fn decl_of(name: &str) -> Option<&'static Decl> {
    DECLS.iter().find(|decl| decl.name == name)
}

pub fn written() -> impl Iterator<Item = &'static Decl> {
    DECLS.iter().chain(STREAMS)
}

pub fn written_of(name: &str) -> Option<&'static Decl> {
    written().find(|decl| decl.name == name)
}

pub fn kept(decl: &Decl, column: &dataset::ColumnSpec) -> bool {
    !matches!(column.kind, dataset::CellKind::Paint | dataset::CellKind::Art) && column.key != "name" && !decl.display.contains(&column.key)
}
