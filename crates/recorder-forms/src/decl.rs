use recording_format::Carry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Total,
    Log,
    Spans,
    Points,
    Counts,
    Series,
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

const fn walked(name: &'static str, shape: Shape, carry: Carry, why: &'static str) -> Decl {
    Decl { name, shape, carry, display: &[], not_live: Some(why), walked: true }
}

pub const NOT_LIVE_APM: &str = "Player actions are read from the recording's command packets when asked: the recorder keeps each packet as it arrives, often after the hour it describes was written, so it writes no form of them";
pub const NOT_LIVE_CLOCK: &str = "The campaign clock is read from the recording's command packets when asked: the recorder keeps each packet as it arrives, often after the hour it describes was written, so it writes no form of it";

pub const NOT_LIVE_CLOCK_CHANGES: &str = "Pause and speed changes are read from the recording's command packets when asked: the recorder keeps each packet as it arrives, often after the hour it describes was written, so it writes no form of them";

const CATEGORY_DISPLAY: &[&str] = &["factory", "category", "category-key"];
const SPENDING_DISPLAY: &[&str] = &["factory", "category", "category-key", "reworks"];
const REWORKED_DISPLAY: &[&str] = &["factory", "category", "category-key", "type", "from", "to"];

pub const DECLS: &[Decl] = &[
    decl("wars.casualty-totals", Shape::Points, Carry::None, &[]),
    decl("wars.casualty-pairs", Shape::Points, Carry::None, &[]),
    decl("wars.casualty-breakdown", Shape::Points, Carry::None, &[]),
    decl("wars.contributions", Shape::Points, Carry::None, &[]),
    decl("wars.faction-names", Shape::Log, Carry::None, &["faction-name"]),
    decl("wars.territory-transfers", Shape::Total, Carry::None, &[]),
    decl("wars.war-labels", Shape::Log, Carry::None, &["label"]),
    decl("land.division-choices", Shape::Log, Carry::None, &["template", "level-name", "awards"]),
    decl("land.leader-choices", Shape::Log, Carry::None, &[]),
    decl("land.leader-career", Shape::Points, Carry::None, &["rank"]),
    decl("land.leader-commands", Shape::Spans, Carry::None, &[]),
    decl("land.leader-command-names", Shape::Log, Carry::Union, &[]),
    decl("land.service-record", Shape::Log, Carry::None, &["title", "place"]),
    decl("land.losses-month-totals", Shape::Points, Carry::None, &[]),
    decl("land.equipment-losses-months", Shape::Points, Carry::None, &[]),
    decl("intelligence.raids", Shape::Total, Carry::None, &[]),
    decl("intelligence.decryption", Shape::Points, Carry::None, &[]),
    decl("intelligence.agency-upgrades", Shape::Points, Carry::None, &[]),
    decl("air.aces", Shape::Points, Carry::None, &["country", "aircraft", "killer"]),
    decl("air.bombing", Shape::Total, Carry::None, &[]),
    decl("naval.losses", Shape::Points, Carry::None, &[]),
    decl("air.losses", Shape::Points, Carry::None, &[]),
    decl("air.bombing-totals", Shape::Points, Carry::None, &[]),
    decl("wars.scoreboard", Shape::Points, Carry::None, &[]),
    decl("production.produced-types", Shape::Points, Carry::None, &["factory", "category", "category-key", "type-key"]),
    decl("production.produced-models", Shape::Points, Carry::None, &["type-name", "factory", "category", "category-key", "type-key", "reworks"]),
    decl("production.lines", Shape::Points, Carry::None, CATEGORY_DISPLAY),
    decl("production.conversions", Shape::Points, Carry::None, REWORKED_DISPLAY),
    decl("naval.refit-history", Shape::Points, Carry::None, REWORKED_DISPLAY),
    decl("naval.sunk-classes", Shape::Total, Carry::None, &[]),
    walked("players.apm", Shape::Total, Carry::Local, NOT_LIVE_APM),
    walked("players.player-apm", Shape::Total, Carry::Local, NOT_LIVE_APM),
    walked("players.clock", Shape::Total, Carry::Local, NOT_LIVE_CLOCK),
    walked("players.clock-changes", Shape::Total, Carry::Local, NOT_LIVE_CLOCK_CHANGES),
    decl("politics.focus", Shape::Points, Carry::None, &[]),
    decl("politics.idea-names", Shape::Log, Carry::Union, &["category", "slot", "description"]),
    decl("politics.active-ideas", Shape::Spans, Carry::None, &["category", "slot", "description"]),
    decl("politics.power-spending", Shape::Total, Carry::None, &[]),
    decl("production.losses", Shape::Total, Carry::None, CATEGORY_DISPLAY),
    decl("production.repairs", Shape::Total, Carry::None, CATEGORY_DISPLAY),
    decl("economy.trade-totals", Shape::Points, Carry::None, &[]),
    decl("economy.licence-totals", Shape::Points, Carry::None, &[]),
    decl("research.technologies", Shape::Log, Carry::Union, &["folder-name"]),
    decl("production.type-names", Shape::Log, Carry::Union, &[]),
    decl("research.projects", Shape::Points, Carry::Local, &["scientist", "specialization"]),
    decl("research.project-names", Shape::Log, Carry::Local, &["specialization"]),
    decl("wars.faction-rules", Shape::Spans, Carry::None, &["subtitle"]),
    decl("wars.participants", Shape::Spans, Carry::None, &[]),
    decl("economy.market-ledger", Shape::Log, Carry::None, &["equipment"]),
    decl("intelligence.operations-log", Shape::Log, Carry::None, &["operation", "outcome"]),
    decl("intelligence.raid-log", Shape::Log, Carry::None, &["raid-type", "place"]),
    decl("land.battles-log", Shape::Log, Carry::None, &["place", "province"]),
    decl("land.battle-links", Shape::Log, Carry::Concatenate, &[]),
    decl("land.battle-details", Shape::Log, Carry::Concatenate, &["place", "terrain"]),
    decl("naval.battles-log", Shape::Log, Carry::Concatenate, &["battle"]),
    decl("naval.battle-links", Shape::Log, Carry::Concatenate, &[]),
    decl("naval.battle-details", Shape::Log, Carry::Concatenate, &["place"]),
    decl("naval.sinkings-log", Shape::Log, Carry::None, &["ship", "class", "sea_zone", "cause"]),
    decl("politics.feed", Shape::Log, Carry::Concatenate, &["date", "event"]),
    decl("politics.decisions", Shape::Log, Carry::Concatenate, &["decision", "category", "place", "token", "price"]),
    decl("politics.event-choices", Shape::Log, Carry::None, &["event", "option", "description", "letter", "token"]),
    decl("production.construction-log", Shape::Log, Carry::None, &["building", "place"]),
    decl("production.spending", Shape::Points, Carry::None, SPENDING_DISPLAY),
    decl("production.construction", Shape::Points, Carry::None, &[]),
    decl("production.civilian-use", Shape::Points, Carry::None, &[]),
    decl("production.spending-months", Shape::Total, Carry::None, &[]),
    decl("land.losses-months", Shape::Total, Carry::None, &[]),
    decl("production.spending-month-totals", Shape::Points, Carry::None, &[]),
    decl("production.produced", Shape::Total, Carry::None, &[]),
    decl("world.threat-events", Shape::Log, Carry::Concatenate, &[]),
    decl("politics.government-changes", Shape::Log, Carry::Local, &[]),
];

pub const STREAMS: &[Decl] = &[
    decl("diplomacy.autonomy", Shape::Total, Carry::Local, &[]),
    decl("economy.resource-series", Shape::Total, Carry::Local, &[]),
    decl("economy.fuel-branches", Shape::Total, Carry::Local, &[]),
    decl("politics.command-power", Shape::Total, Carry::Local, &[]),
    decl("wars.occupiers", Shape::Total, Carry::Local, &[]),
    decl("wars.faction-strength", Shape::Total, Carry::Local, &[]),
    decl("wars.occupation-reserve", Shape::Total, Carry::Local, &[]),
    decl("world.tension", Shape::Total, Carry::Local, &[]),
    decl("diplomacy.subjects", Shape::Spans, Carry::Local, &[]),
    decl("diplomacy.civil-wars", Shape::Spans, Carry::Local, &[]),
    decl("diplomacy.pacts", Shape::Spans, Carry::Local, &[]),
    decl("wars.faction-history", Shape::Spans, Carry::Local, &[]),
    decl("politics.ideas", Shape::Spans, Carry::Local, &[]),
    decl("politics.ruling-party", Shape::Spans, Carry::Local, &[]),
    decl("research.history", Shape::Spans, Carry::Local, &[]),
    decl("research.project-history", Shape::Spans, Carry::Local, &[]),
    decl("diplomacy.peace-log", Shape::Log, Carry::Concatenate, &["winner", "loser", "terms"]),
    decl("diplomacy.war-goal-removals", Shape::Log, Carry::Concatenate, &["name", "target", "place"]),
    decl("land.division-log", Shape::Counts, Carry::Local, &[]),
];

pub const CHAIN_SERIES: &[Decl] = &[
    decl("land.army", Shape::Series, Carry::Local, &[]),
    decl("world.factories", Shape::Series, Carry::Local, &[]),
    decl("air.force-parts", Shape::Series, Carry::Local, &[]),
    decl("air.superiority", Shape::Series, Carry::Local, &[]),
    decl("air.superiority-sides", Shape::Series, Carry::Local, &[]),
    decl("naval.convoys", Shape::Series, Carry::Local, &[]),
    decl("naval.supremacy", Shape::Series, Carry::Local, &[]),
    decl("politics.parties", Shape::Series, Carry::Local, &[]),
    decl("politics.power-balance", Shape::Series, Carry::Local, &[]),
    decl("production.stockpile", Shape::Series, Carry::Local, &[]),
    decl("world.weather", Shape::Series, Carry::Local, &[]),
    decl("world.weather-modifiers", Shape::Series, Carry::Local, &[]),
    decl("world.weather-temperature", Shape::Series, Carry::Local, &[]),
];

pub fn decl_of(name: &str) -> Option<&'static Decl> {
    DECLS.iter().find(|decl| decl.name == name)
}

pub fn written() -> impl Iterator<Item = &'static Decl> {
    DECLS.iter().chain(STREAMS).chain(CHAIN_SERIES)
}

pub fn written_of(name: &str) -> Option<&'static Decl> {
    written().find(|decl| decl.name == name)
}

pub fn kept(decl: &Decl, column: &dataset::ColumnSpec) -> bool {
    !matches!(column.kind, dataset::CellKind::Paint | dataset::CellKind::Art) && column.key != "name" && !decl.display.contains(&column.key)
}
