use views::registry::{
    ChildColumns, ChildNaming, Country, Finish, Hides, Label, Naming, Numbered, Part, Resolve,
    ResolveChild, Resolver, Row, ShallowResolve, When, COUNTRY_UNNAMED, UNPLACED, UNRESOLVED,
};

const BREAKDOWN_PARTS: &str = "This recording does not hold this enemy's name";
const CAPITULATED: &str = "This recording does not hold this country's name";
const WAR_LABEL: &str = "This recording does not hold this war's name";
const FACTION_NAME: &str = "This recording does not hold this faction's name";
const FACTION_RULE: &str = "This recording does not hold the name of this rule, doctrine, programme or upgrade";
const LEADER: &str = "This recording does not hold this commander's name, picture or rank";
const DIVISION: &str = "This recording does not hold this division's name or picture";
const COMMAND: &str = "This recording does not hold this formation's or trait's name";
const FOCUS: &str = "This recording does not hold this focus's name or picture";
const IDEA: &str = "This recording does not hold this idea's name or picture";
const TECHNOLOGY: &str = "This recording does not hold this technology's name or picture";
const PROJECT: &str = "This recording does not hold this special project's name or picture";
const ACE: &str = "This recording does not hold this ace's name, portrait, aircraft or killer";
const MARKET: &str = "This recording does not hold this equipment's name or picture";
const OPERATION: &str = "This recording does not hold this operation's name, picture or description";
const RAID: &str = "This recording does not hold this raid's type or place";
const LAND_PLACE: &str = "This recording does not hold this battle's place or terrain";
const LAND_LOG_PLACE: &str = "This recording does not hold this battle's place";
const SEA_PLACE: &str = "This recording does not hold this naval battle's place";
const SEA_DETAIL_PLACE: &str = "This naval battle's place is not looked up from the recording yet";
const SINKING: &str = "This recording does not hold this ship's name, class, picture, sea zone or cause";
const DECISION: &str = "This recording does not hold this decision's name, category or place";
const EVENT: &str = "This recording does not hold this event's title, option, description or picture";
const CONSTRUCTION: &str = "This recording does not hold this project's building or place";
const MONTH_PART: &str = "This recording does not hold this part's name";
const SERVICE: &str = "This recording does not hold this entry's title, picture or place";
const EQUIPMENT_PART: &str = "This recording does not hold this equipment's or cause's name";
const PEACE: &str = "This recording does not hold the names of this peace settlement's countries and states";
const FEED: &str = "This recording does not hold this event's date, item or details";
const SPENT: &str = "This recording does not hold this spending's category, kind or item";
const BUILT: &str = "This recording does not hold this spending's source, purpose or item";
const LINE: &str = "This recording does not hold this production line's design, type, category or organisation";
const CONVERSION: &str = "This recording does not hold this conversion's designs, type or category";
const REFIT: &str = "This recording does not hold this refit's designs, type or category";
const PRODUCED_TYPE: &str = "This recording does not hold this equipment type's name or picture";
const PRODUCED_MODEL: &str = "This recording does not hold this design's or its type's name or picture";
const LICENSED_DESIGN: &str = "This recording does not hold this licensed design's name or picture";
const CIVILIAN_PART: &str = "This recording does not hold this civilian factory use's name";
const BOMBED: &str = "This recording does not hold this building's or state's name";

fn every_row(_: &str) -> Row {
    Row::Country
}

fn resolved_and_country(_: &str) -> Row {
    Row::Both
}

fn owner_or_pair(key: &str) -> Row {
    if key.contains('>') { Row::Empty } else { Row::Country }
}

fn owner_war_or_enemy(key: &str) -> Row {
    match key.matches('/').count() {
        0 if !key.starts_with('~') => Row::Country,
        0..=2 => Row::Resolved,
        _ => Row::Refused,
    }
}

fn owner_or_part(key: &str) -> Row {
    if key.contains('/') { Row::Resolved } else { Row::Country }
}

fn country_or_model(key: &str) -> Row {
    if key.starts_with("C/") { Row::Both } else { Row::Resolved }
}

fn war_or_capitulation(key: &str) -> Row {
    if key.starts_with("c:") || key.starts_with("w:") { Row::Resolved } else { Row::Empty }
}

const fn country(row: fn(&str) -> Row, refused: &'static str, part: Part, hour: When, slots: bool) -> Option<Country> {
    Some(Country { name: dataset::NAME.key, paint: dataset::PAINT.key, art: dataset::ART.key, row, refused, part, hour, slots })
}

const fn naming(dataset: &'static str, country: Option<Country>, rest: &'static str) -> Naming {
    Naming { dataset, country, rest, resolver: None, shallow: None, child: None, hides: None, numbered: None }
}

const fn shallow_resolved(naming: Naming, shallow: ShallowResolve) -> Naming {
    Naming { shallow: Some(shallow), ..naming }
}

const fn numbered(naming: Naming, numbered: Numbered) -> Naming {
    Naming { numbered: Some(numbered), ..naming }
}

const fn hiding(naming: Naming, hides: Hides) -> Naming {
    Naming { hides: Some(hides), ..naming }
}

const fn resolved(naming: Naming, key: Option<&'static str>, columns: &'static [&'static str], resolve: Resolve) -> Naming {
    Naming { resolver: Some(Resolver { key, columns, resolve, pure: true, varies: false }), ..naming }
}

const fn row_resolved(naming: Naming, key: Option<&'static str>, columns: &'static [&'static str], resolve: Resolve) -> Naming {
    Naming { resolver: Some(Resolver { key, columns, resolve, pure: false, varies: false }), ..naming }
}

const fn varying(naming: Naming, key: Option<&'static str>, columns: &'static [&'static str], resolve: Resolve) -> Naming {
    Naming { resolver: Some(Resolver { key, columns, resolve, pure: false, varies: true }), ..naming }
}

const fn with_children(naming: Naming, columns: ChildColumns, resolve: ResolveChild) -> Naming {
    Naming { child: Some(ChildNaming { columns, resolve }), ..naming }
}

const PARTS: [&str; 3] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key];
const CATEGORISED_PARTS: [&str; 7] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, "factory", "category", "category-art", "category-key"];
const SPENT_PARTS: [&str; 8] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, "factory", "category", "category-art", "category-key", "reworks"];

pub(super) const NAMINGS: &[Naming] = &[
    naming("wars.casualty-totals", country(every_row, "", Part::Key, When::Asked, true), ""),
    naming("wars.casualty-pairs", country(owner_or_pair, "", Part::Key, When::Asked, true), ""),
    varying(
        naming("wars.casualty-breakdown", country(owner_war_or_enemy, BREAKDOWN_PARTS, Part::Last, When::Asked, true), BREAKDOWN_PARTS),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::PAINT.key, dataset::ART.key],
        native_wars::casualty_breakdown::named,
    ),
    naming("wars.territory-transfers", country(every_row, "", Part::Key, When::AtMost("read-hour"), false), ""),
    naming("wars.contributions", country(every_row, "", Part::AfterColon, When::Cell("as-of"), true), ""),
    varying(
        naming("wars.war-labels", country(war_or_capitulation, CAPITULATED, Part::Key, When::Asked, true), WAR_LABEL),
        Some(dataset::NAME.key),
        &["label", dataset::NAME.key, dataset::PAINT.key, dataset::ART.key],
        native_wars::war_history::named,
    ),
    row_resolved(naming("wars.faction-names", None, FACTION_NAME), Some(dataset::NAME.key), &[dataset::NAME.key], native_wars::factions::named),
    varying(naming("wars.faction-rules", None, FACTION_RULE), Some(dataset::NAME.key), &[dataset::NAME.key, "subtitle"], native_wars::faction_rules::named),
    resolved(naming("land.leader-choices", None, LEADER), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key], native_land::leader_choices::named),
    varying(
        naming("land.leader-career", None, LEADER),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::ART.key, "rank", "flag"],
        native_land::leader_career::named,
    ),
    varying(
        naming("land.division-choices", None, DIVISION),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::ART.key, "flag", "template", "level-name", "awards"],
        native_land::division_choices::named,
    ),
    resolved(naming("land.leader-command-names", None, COMMAND), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key], native_land::leader_commands::named),
    varying(naming("politics.focus", None, FOCUS), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key, "duration"], native_politics::focus::named),
    resolved(
        naming("politics.idea-names", None, IDEA),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::ART.key, "category", "slot", "description"],
        native_politics::ideas::named,
    ),
    hiding(
        varying(
            naming("politics.active-ideas", None, IDEA),
            Some(dataset::NAME.key),
            &[dataset::NAME.key, dataset::ART.key, "category", "slot", "description"],
            native_politics::ideas::named,
        ),
        native_politics::ideas::hidden,
    ),
    resolved(naming("production.type-names", None, PRODUCED_TYPE), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key], native_production::type_names::named),
    varying(
        naming("research.technologies", None, TECHNOLOGY),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, "folder-name"],
        native_research::history::technologies_named,
    ),
    resolved(
        naming("research.projects", None, PROJECT),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::ART.key, "scientist", "scientist-art", "specialization"],
        native_research::projects::projects_named,
    ),
    varying(
        naming("research.project-names", None, PROJECT),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, "specialization"],
        native_research::projects::project_names_named,
    ),
    varying(
        naming(
            "air.aces",
            Some(Country { name: "country", paint: "", art: "flag", row: resolved_and_country, refused: "", part: Part::Cell("country-tag"), hour: When::Asked, slots: true }),
            ACE,
        ),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, dataset::ART.key, "aircraft", "aircraft-art", "killer"],
        native_air::aces::named,
    ),
    with_children(
        resolved(naming("economy.market-ledger", None, MARKET), Some("equipment"), &["equipment", "equipment-art"], native_economy::ledger::named),
        native_economy::ledger::child_columns,
        native_economy::ledger::child_named,
    ),
    resolved(naming("intelligence.operations-log", None, OPERATION), Some("operation"), &["operation", "art", "outcome"], native_intelligence::operations_log::named),
    resolved(naming("intelligence.raid-log", None, RAID), Some("raid-type"), &["raid-type", "place"], native_intelligence::raid_log::named),
    numbered(
        resolved(naming("land.battles-log", None, LAND_LOG_PLACE), Some("place"), &["place", "province"], native_land::battles_log::named),
        Numbered { column: "number", by: "place", missing: native_land::battles_log::NOT_NUMBERED },
    ),
    resolved(naming("land.battle-details", None, LAND_PLACE), Some("place"), &["place", "terrain"], native_land::detail::land_battle::named),
    resolved(naming("naval.battles-log", None, SEA_PLACE), Some("battle"), &["battle"], native_naval::battles_log::named),
    with_children(
        resolved(naming("naval.battle-details", None, SEA_DETAIL_PLACE), Some("place"), &["place"], native_naval::detail::naval_battle::named),
        native_naval::detail::naval_battle::child_columns,
        native_naval::detail::naval_battle::child_named,
    ),
    resolved(naming("naval.sinkings-log", None, SINKING), Some("ship"), &["ship", "class", "art", "sea_zone", "cause"], native_naval::sinkings_log::named),
    resolved(naming("politics.decisions", None, DECISION), Some("decision"), &["decision", "category", "art", "place", "token", "price"], native_politics::feed_logs::decisions_named),
    with_children(
        hiding(
            resolved(naming("politics.event-choices", None, EVENT), Some("event"), &["event", "option", "description", "art", "letter", "token"], native_politics::feed_logs::choices_named),
            native_politics::feed_logs::choice_hidden,
        ),
        native_politics::feed_logs::child_columns,
        native_politics::feed_logs::child_named,
    ),
    resolved(naming("production.construction-log", None, CONSTRUCTION), Some("building"), &["building", "building-art", "place"], native_production::construction_log::named),
    resolved(naming("land.service-record", None, SERVICE), Some("title"), &["art", "title", "place"], native_land::service_record::named),
    resolved(naming("land.losses-month-totals", None, MONTH_PART), Some(dataset::NAME.key), &[dataset::NAME.key], native_land::losses_month_totals::named),
    resolved(naming("land.equipment-losses-months", None, MONTH_PART), Some(dataset::NAME.key), &[dataset::NAME.key], native_land::losses_month_totals::named),
    with_children(
        resolved(naming("diplomacy.peace-log", None, PEACE), Some("winner"), &["winner", "winner-art", "loser", "loser-art", "terms"], native_diplomacy::peace_log::named),
        native_diplomacy::peace_log::child_columns,
        native_diplomacy::peace_log::child_named,
    ),
    with_children(
        shallow_resolved(
            hiding(resolved(naming("politics.feed", None, FEED), Some("event"), &["date", "event", "art"], native_politics::feed::named), native_politics::feed::hidden),
            native_politics::feed::named_shallow,
        ),
        native_politics::feed::child_columns,
        native_politics::feed::child_named,
    ),
    resolved(naming("politics.power-spending", country(owner_or_part, SPENT, Part::Key, When::Asked, true), SPENT), Some(dataset::NAME.key), &PARTS, native_politics::power_spending::named),
    resolved(naming("economy.licence-totals", None, LICENSED_DESIGN), Some(native_economy::licences::COL_DESIGN), &[native_economy::licences::COL_DESIGN, native_economy::licences::COL_ART], native_economy::licences::named),
    resolved(naming("production.repairs", country(owner_or_part, EQUIPMENT_PART, Part::Key, When::Asked, true), EQUIPMENT_PART), Some(dataset::NAME.key), &CATEGORISED_PARTS, native_production::repairs::named),
    resolved(naming("production.losses", country(owner_or_part, EQUIPMENT_PART, Part::Key, When::Asked, true), EQUIPMENT_PART), Some(dataset::NAME.key), &CATEGORISED_PARTS, native_production::losses::named),
    resolved(naming("production.spending", country(owner_or_part, BUILT, Part::Key, When::Asked, true), BUILT), Some(dataset::NAME.key), &SPENT_PARTS, native_production::spending::named),
    resolved(naming("production.construction", country(owner_or_part, BUILT, Part::Key, When::Asked, true), BUILT), Some(dataset::NAME.key), &PARTS, native_production::construction::named),
    resolved(naming("production.civilian-use", None, CIVILIAN_PART), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::PAINT.key], native_production::civilian_use::named),
    resolved(naming("air.bombing", country(owner_or_part, BOMBED, Part::Key, When::Asked, true), BOMBED), Some(dataset::NAME.key), &PARTS, native_air::bombing::named),
    varying(naming("production.lines", None, LINE), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key, "equipment", "factory", "category", "category-art", "category-key", "mio-art", "mio"], native_production::lines::named),
    resolved(naming("production.conversions", None, CONVERSION), Some("to"), &native_production::conversions::NAMED_COLUMNS, native_production::conversions::named),
    resolved(naming("naval.refit-history", None, REFIT), Some("to"), &native_naval::refit_history::NAMED_COLUMNS, native_naval::refit_history::named),
    resolved(naming("production.produced-types", None, PRODUCED_TYPE), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key, "factory", "category", "category-art", "category-key", "type-key"], native_production::produced_types::named),
    resolved(
        naming("production.produced-models", country(country_or_model, PRODUCED_MODEL, Part::Last, When::Asked, true), PRODUCED_MODEL),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, "type-name", "factory", "category", "category-art", "category-key", "type-key", "reworks", dataset::ART.key],
        native_production::detail::produced::named,
    ),
];

pub(super) const LABELS: &[(&str, Label)] = &[("naval.sunk-classes", native_naval::sunk_classes::column_label)];

pub(super) const FINISHED: &[(&str, Finish)] = &[("wars.casualty-breakdown", native_wars::casualty_breakdown::finish_names)];

pub(super) const UNNAMED_WHYS: &[&str] = &[ACE, BOMBED, BREAKDOWN_PARTS, BUILT, CAPITULATED, CIVILIAN_PART, COMMAND, CONSTRUCTION, CONVERSION, COUNTRY_UNNAMED, DECISION, DIVISION, EQUIPMENT_PART, EVENT, FACTION_NAME, FACTION_RULE, FEED, FOCUS, IDEA, LAND_LOG_PLACE, LAND_PLACE, LEADER, LICENSED_DESIGN, LINE, MARKET, MONTH_PART, OPERATION, PEACE, PRODUCED_MODEL, PRODUCED_TYPE, PROJECT, RAID, REFIT, SEA_DETAIL_PLACE, SEA_PLACE, SERVICE, SINKING, SPENT, TECHNOLOGY, UNPLACED, UNRESOLVED, WAR_LABEL];
