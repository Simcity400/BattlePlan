use std::sync::Arc;

use dataset::keyed::{NameKey, Named};
use dataset::{CellKind, Descriptor, Facts, Identities, Identity};
use widget_data::TextValue;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};

pub const UNRESOLVED: &str = "names not resolved";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Country,
    Empty,
    Refused,
    Resolved,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Key,
    Last,
    AfterColon,
    Cell(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Asked,
    Cell(&'static str),
    AtMost(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Country {
    pub name: &'static str,
    pub paint: &'static str,
    pub art: &'static str,
    pub row: fn(&str) -> Row,
    pub refused: &'static str,
    pub part: Part,
    pub hour: When,
    pub slots: bool,
}

pub type Resolve = fn(&Facts, &str, Option<&NameKey>, i32) -> Option<Named>;
pub type ShallowResolve = fn(&Facts, &[Cell], Option<&NameKey>) -> Option<Vec<Cell>>;

#[derive(Clone, Copy, Debug)]
pub struct Resolver {
    pub key: Option<&'static str>,
    pub columns: &'static [&'static str],
    pub resolve: Resolve,
    pub pure: bool,
}

pub type Hides = fn(&Facts, &NameKey) -> bool;

pub type ChildColumns = fn(&NameKey) -> Option<&'static [&'static str]>;
pub type ResolveChild = fn(&Facts, &NameKey) -> Option<Vec<Cell>>;

#[derive(Clone, Copy, Debug)]
pub struct ChildNaming {
    pub columns: ChildColumns,
    pub resolve: ResolveChild,
}

#[derive(Clone, Copy, Debug)]
pub struct Numbered {
    pub column: &'static str,
    pub by: &'static str,
    pub missing: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Naming {
    pub dataset: &'static str,
    pub country: Option<Country>,
    pub rest: &'static str,
    pub resolver: Option<Resolver>,
    pub shallow: Option<ShallowResolve>,
    pub child: Option<ChildNaming>,
    pub hides: Option<Hides>,
    pub numbered: Option<Numbered>,
}

const BREAKDOWN_PARTS: &str = "An enemy row is named by the hour the enemy last fought, and this row keeps no such hour";
const CAPITULATED: &str = "A capitulated country is named by who held its slot at the hour its row was first seen, and this row keeps no such hour";
const WAR_LABEL: &str = "A war's label is made from its name rule and the names of its sides, whose keys the recorder does not keep in this format";
const FACTION_NAME: &str = "A faction's name is its stored name or its template's, and this row keeps neither";
const FACTION_RULE: &str = "A faction rule, doctrine, programme or upgrade is named by its token, and this row keeps none";
const LEADER: &str = "A commander is named, pictured and ranked by its character token and kind, which the recorder does not keep per row in this format";
const DIVISION: &str = "A division is named and pictured by its name parts, template and icon fields, which the recorder does not keep per row in this format";
const COMMAND: &str = "A formation or trait is named by its token, which the recorder does not keep per row in this format";
const FOCUS: &str = "A focus is named and pictured by its token, which the recorder does not keep per row in this format";
const IDEA: &str = "An idea is named and pictured by its token, character, category and slot, which the recorder does not keep per row in this format";
const EQUIPMENT_TYPE: &str = "An equipment type is named and pictured by its archetype token, and the recorder keeps only the token in this format";
const TECHNOLOGY: &str = "A technology is named and pictured by its token and database index, and the recorder keeps only the token in this format";
const PROJECT: &str = "A special project is named and pictured by its definition token, which the recorder does not keep per row in this format";
const ACE: &str = "An ace's name, portrait, aircraft and killer come from its recorded names, presentation, wing and death, which the recorder does not keep in this format";
const MARKET: &str = "A market entry's equipment is named and pictured by its design, whose variant id the recorder does not keep per row in this format";
const OPERATION: &str = "An operation is named, pictured and described by its definition token and its completion, which the recorder does not keep per row in this format";
const RAID: &str = "A raid's type and place are named by its raid type token and its target's province, state or region id, which the recorder does not keep per row in this format";
const LAND_PLACE: &str = "A battle's place and terrain are named from its province through the recording's place tables, map definitions and localisation, and this occurrence keeps no place query";
const LAND_LOG_PLACE: &str = "A battle's place is named from its province through the recording's place tables, and this occurrence keeps none";
const SEA_PLACE: &str = "A naval battle's place is named from its sea zone's province through the recording's strategic regions and localisation; the battles log does not keep that province";
const SEA_DETAIL_PLACE: &str = "A naval battle's place is named from its kept province and port strike through the recording's strategic regions and localisation, which the reader does not look up yet";
const SINKING: &str = "A sunk ship's name, class, picture, sea zone and cause come from its recorded name, class token, province and killer, which the recorder does not keep per row in this format";
const DECISION: &str = "A decision, its category and its place are named by its token and state target with the deciding country's tag, cosmetic tag and ruling group at the hour, which the recorder does not keep per row in this format";
const EVENT: &str = "An event's title, option, option letter, description and picture are named by its event token and option, which the recorder does not keep per row in this format";
const CONSTRUCTION: &str = "A project's building and place are named by its building type token and state ids, which the recorder does not keep per row in this format";
const MONTH_PART: &str = "A month's part is named from its source, its army group's recorded name or its equipment type, which this row keeps no key of";
const SERVICE: &str = "A service record entry's title, picture and place come from its kind, medal token and province or state id, which the recorder does not keep per row in this format";
const UNPLACED: &str = "This ace's country is not placed, and the reason is not kept in this format";
const EQUIPMENT_PART: &str = "An equipment type, design or cause is named from its token, design or cause, which this row keeps none of";
const PEACE: &str = "A peace settlement's countries and states are named by the tags that held its sides at the hour it was read and its states' recorded names, which this occurrence keeps none of";
const FEED: &str = "A feed event's date, item and details are named from their kept keys: the event, decision, window, weapon, faction, project, state or province each names and, for a guarantee or strike dated before its session, who held its countries' tags then";
const SPENT: &str = "A spending category, kind or item is named from its cause, tokens, definitions and target country, which this row keeps none of";
const BUILT: &str = "A spending source, purpose, equipment type, design or building type is named from its tokens, definitions and localisation, which this row keeps none of";
const LINE: &str = "A production line's design, its equipment type, its category and its organisation are named and pictured from the design's definition and the organisation's localisation key, owner and sprites, which this row keeps none of";
const PRODUCED_TYPE: &str = "An equipment type is named and pictured from its token's spelling, which this row keeps none of";
const PRODUCED_MODEL: &str = "A produced design and its type are named and pictured from the design's definition and its type token's spelling, which this row keeps none of";
const LICENSED_DESIGN: &str = "A licensed design is named and pictured from its kept design key, which this row keeps none of";
const CIVILIAN_PART: &str = "A civilian factory use part is named from its fixed name, its building token's spelling or the game's source key and localisation, which this row keeps none of";
const BOMBED: &str = "A bombed building type or state is named from its building token or state id and names, which this row keeps none of";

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
    Naming { resolver: Some(Resolver { key, columns, resolve, pure: true }), ..naming }
}

const fn varying(naming: Naming, key: Option<&'static str>, columns: &'static [&'static str], resolve: Resolve) -> Naming {
    Naming { resolver: Some(Resolver { key, columns, resolve, pure: false }), ..naming }
}

const fn with_children(naming: Naming, columns: ChildColumns, resolve: ResolveChild) -> Naming {
    Naming { child: Some(ChildNaming { columns, resolve }), ..naming }
}

const PARTS: [&str; 3] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key];
const CATEGORISED_PARTS: [&str; 7] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, "factory", "category", "category-art", "category-key"];
const SPENT_PARTS: [&str; 8] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, "factory", "category", "category-art", "category-key", "reworks"];

pub const NAMINGS: &[Naming] = &[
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
    varying(naming("wars.faction-names", None, FACTION_NAME), Some(dataset::NAME.key), &[dataset::NAME.key], native_wars::factions::named),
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
    varying(naming("politics.focus", None, FOCUS), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key], native_politics::focus::named),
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
    resolved(naming("production.type-names", None, EQUIPMENT_TYPE), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key], native_production::type_names::named),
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
    resolved(naming("politics.decisions", None, DECISION), Some("decision"), &["decision", "category", "art", "place", "token"], native_politics::feed_logs::decisions_named),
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
    resolved(naming("production.lines", None, LINE), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key, "equipment", "factory", "category", "category-art", "category-key", "mio-art", "mio"], native_production::lines::named),
    resolved(naming("production.produced-types", None, PRODUCED_TYPE), Some(dataset::NAME.key), &[dataset::NAME.key, dataset::ART.key, "factory", "category", "category-art", "category-key", "type-key"], native_production::produced_types::named),
    resolved(
        naming("production.produced-models", country(country_or_model, PRODUCED_MODEL, Part::Last, When::Asked, true), PRODUCED_MODEL),
        Some(dataset::NAME.key),
        &[dataset::NAME.key, "type-name", "factory", "category", "category-art", "category-key", "type-key", "reworks", dataset::ART.key],
        native_production::detail::produced::named,
    ),
];

pub type Label = fn(&Facts, &NameKey) -> Option<String>;

pub const LABELS: &[(&str, Label)] = &[("naval.sunk-classes", native_naval::sunk_classes::column_label)];

pub fn label_of(name: &str) -> Option<Label> {
    LABELS.iter().find(|(dataset, _)| *dataset == name).map(|&(_, label)| label)
}

pub fn labels_bytes(labels: &[(Arc<str>, NameKey)]) -> Vec<u8> {
    let mut w = Writer::default();
    w.list(labels, |w, (column, key)| {
        w.str(column);
        key.put(w);
    });
    w.bytes
}

pub fn labels_of(bytes: &[u8]) -> Result<Vec<(Arc<str>, NameKey)>, CodecError> {
    Reader::new(bytes).list(|r| Ok((r.str()?, NameKey::take(r)?)))
}

pub fn labelled(dataset: &'static str, mut columns: Vec<Column>, stored: &[u8], facts: &Facts) -> Result<Vec<Column>, String> {
    let held = labels_of(stored).map_err(|why| format!("column label keys that do not read: {why:?}"))?;
    if held.is_empty() {
        return Ok(columns);
    }
    let label = label_of(dataset).ok_or_else(|| "column label keys for a dataset whose labels are not named".to_owned())?;
    for (key, named) in held {
        let column = columns.iter_mut().find(|column| column.key == key).ok_or_else(|| format!("a label key for column {key}, which the form does not hold"))?;
        let resolved = facts.resolved.cells(dataset, &named, || label(facts, &named).map(|text| vec![Cell::Key(RowKey::new(text))]));
        let Some([Cell::Key(text)]) = resolved.as_deref() else { return Err(format!("a label key for column {key} that names nothing")) };
        column.label = Arc::from(text.as_str());
    }
    Ok(columns)
}

pub type Finish = fn(&[Column], &mut [(RowKey, Vec<Cell>)]);

const FINISHED: &[(&str, Finish)] = &[("wars.casualty-breakdown", native_wars::casualty_breakdown::finish_names)];

pub fn finish_of(name: &str) -> Option<Finish> {
    FINISHED.iter().find(|(dataset, _)| *dataset == name).map(|&(_, finish)| finish)
}

pub fn naming_of(name: &str) -> Option<&'static Naming> {
    NAMINGS.iter().find(|naming| naming.dataset == name)
}

impl Naming {
    pub fn hidden(&self, facts: &Facts, name_key: Option<&NameKey>) -> bool {
        !facts.show_hidden && self.hides.zip(name_key).is_some_and(|(hides, key)| hides(facts, key))
    }

    pub fn country_cell(&self, key: &str) -> bool {
        self.country.is_some_and(|country| !key.is_empty() && [country.name, country.paint, country.art].contains(&key))
    }

    pub fn covers(&self, key: &str) -> bool {
        self.country_cell(key) || !self.rest.is_empty()
    }

    pub fn needs_countries(&self) -> bool {
        self.country.is_some_and(|country| country.slots)
    }

    pub fn key(&self) -> Option<&'static str> {
        self.resolver.and_then(|resolver| resolver.key)
    }

    pub fn resolves(&self, key: &str) -> bool {
        self.resolver.is_some_and(|resolver| resolver.columns.contains(&key))
    }
}

pub fn refused_cell(kind: CellKind, why: &str) -> Cell {
    let why = dataset::fold::reason(&format!("{UNRESOLVED}: {why}"));
    match kind {
        CellKind::Text => Cell::Text(TextValue::NotRecorded(why)),
        CellKind::Value => Cell::Value(widget_data::Value::NotRecorded(why)),
        CellKind::Paint | CellKind::Art => Cell::Empty,
    }
}

fn unnamed(tag: &str, why: &str) -> [Cell; 3] {
    Identity::unknown(tag, &format!("{UNRESOLVED}: {why}")).cells()
}

fn hour_of(cell: &Cell) -> Option<i32> {
    let Cell::Value(value) = cell else { return None };
    let exact = value.exact()?;
    (exact.scale() == 0).then(|| i32::try_from(exact.units()).ok()).flatten()
}

fn text_of(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text)) => Some(text.as_str()),
        _ => None,
    }
}

pub trait Shared {
    fn cells(&self, key: &str) -> Option<[Cell; 3]>;
}

pub struct Columns {
    name: Option<usize>,
    paint: Option<usize>,
    art: Option<usize>,
    part: Option<usize>,
    hour: Option<usize>,
    refused: Vec<(usize, Cell)>,
    row_refused: Cell,
    resolved: Vec<Option<usize>>,
}

impl Columns {
    pub fn of(naming: &Naming, descriptor: &Descriptor, columns: &[&str], dropped: impl Fn(&str) -> bool) -> Columns {
        let at = |key: &str| (!key.is_empty()).then(|| columns.iter().position(|column| *column == key)).flatten();
        let (name, paint, art, part, hour) = match naming.country {
            Some(country) => (
                at(country.name),
                at(country.paint),
                at(country.art),
                match country.part {
                    Part::Cell(key) => at(key),
                    Part::Key | Part::Last | Part::AfterColon => None,
                },
                match country.hour {
                    When::Cell(key) | When::AtMost(key) => at(key),
                    When::Asked => None,
                },
            ),
            None => (None, None, None, None, None),
        };
        let refused = columns
            .iter()
            .enumerate()
            .filter(|&(_, &key)| !naming.country_cell(key) && dropped(key))
            .map(|(at, &key)| (at, refused_cell(descriptor.column(key).map_or(CellKind::Text, |spec| spec.kind), naming.rest)))
            .collect();
        let row_refused = refused_cell(CellKind::Text, naming.country.map_or("", |country| country.refused));
        let resolved = naming.resolver.map_or_else(Vec::new, |resolver| resolver.columns.iter().map(|&key| at(key)).collect());
        Columns { name, paint, art, part, hour, refused, row_refused, resolved }
    }

    #[expect(clippy::too_many_arguments, reason = "a row is filled from its key, its cached cells, its mutable cells, the hour asked, the recording's facts and the countries held at that hour together")]
    pub fn fill_pure_cached(&self, naming: &Naming, key: &str, found: Option<&[Cell]>, cells: &mut [Cell], asked: i32, facts: &Facts, shared: Option<&dyn Shared>) {
        for (at, cell) in &self.refused {
            cells[*at] = cell.clone();
        }
        let row = naming.country.map(|country| (country.row)(key));
        if matches!(row, Some(Row::Country | Row::Empty | Row::Refused)) {
            let country = [self.name, self.paint, self.art];
            for at in self.resolved.iter().flatten().filter(|at| !country.contains(&Some(**at))) {
                cells[*at] = Cell::Empty;
            }
        }
        if matches!(row, None | Some(Row::Resolved | Row::Both)) {
            if let Some(found) = found {
                for (at, cell) in self.resolved.iter().zip(found.iter()) {
                    if let Some(at) = at {
                        cells[*at] = cell.clone();
                    }
                }
                if row != Some(Row::Both) {
                    return;
                }
            }
            let Some(country) = naming.country else { return };
            let named = match (country.row)(key) {
                Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
                Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
                Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
            };
            for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
                if let Some(at) = at {
                    cells[at] = cell;
                }
            }
            return;
        }
        let Some(country) = naming.country else { return };
        let named = match (country.row)(key) {
            Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
            Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
            Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
        };
        for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
            if let Some(at) = at {
                cells[at] = cell;
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "a shallow row fill checks the shallow resolver before falling back to full naming")]
    pub fn fill_shallow(&self, naming: &Naming, key: &str, name_key: Option<&NameKey>, cells: &mut [Cell], asked: i32, facts: &Facts, shared: Option<&dyn Shared>) {
        if let Some(shallow) = naming.shallow
            && let Some(found) = shallow(facts, cells, name_key)
        {
            for (at, cell) in &self.refused {
                cells[*at] = cell.clone();
            }
            for (at, cell) in self.resolved.iter().zip(found) {
                if let Some(at) = at {
                    cells[*at] = cell;
                }
            }
            return;
        }
        self.fill(naming, key, name_key, cells, asked, facts, shared);
    }

    #[expect(clippy::too_many_arguments, reason = "a row is filled from its key, its kept name key, its cells, the hour asked, the recording's facts and the countries held at that hour together")]
    pub fn fill(&self, naming: &Naming, key: &str, name_key: Option<&NameKey>, cells: &mut [Cell], asked: i32, facts: &Facts, shared: Option<&dyn Shared>) {
        for (at, cell) in &self.refused {
            cells[*at] = cell.clone();
        }
        let row = naming.country.map(|country| (country.row)(key));
        if matches!(row, Some(Row::Country | Row::Empty | Row::Refused)) {
            let country = [self.name, self.paint, self.art];
            for at in self.resolved.iter().flatten().filter(|at| !country.contains(&Some(**at))) {
                cells[*at] = Cell::Empty;
            }
        }
        if matches!(row, None | Some(Row::Resolved | Row::Both))
            && let Some(resolver) = naming.resolver.filter(|resolver| resolver.pure)
            && let Some(name_key) = name_key
        {
            if let Some(found) = facts.resolved.cells(naming.dataset, name_key, || match (resolver.resolve)(facts, key, Some(name_key), asked) {
                Some(Named::Cells(found)) => Some(found),
                _ => None,
            }) {
                for (at, cell) in self.resolved.iter().zip(found.iter()) {
                    if let Some(at) = at {
                        cells[*at] = cell.clone();
                    }
                }
                if row != Some(Row::Both) {
                    return;
                }
            }
            let Some(country) = naming.country else { return };
            let named = match (country.row)(key) {
                Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
                Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
                Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
            };
            for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
                if let Some(at) = at {
                    cells[at] = cell;
                }
            }
            return;
        }
        let answer = naming.resolver.filter(|_| matches!(row, None | Some(Row::Resolved | Row::Both))).and_then(|resolver| (resolver.resolve)(facts, key, name_key, asked));
        let by_country = match answer {
            Some(Named::Cells(found)) => {
                for (at, cell) in self.resolved.iter().zip(found) {
                    if let Some(at) = at {
                        cells[*at] = cell;
                    }
                }
                if row != Some(Row::Both) {
                    return;
                }
                false
            }
            Some(Named::Country) => true,
            Some(Named::CountryAt { part, hour, cells: found }) => {
                for (at, cell) in self.resolved.iter().zip(found) {
                    if let Some(at) = at {
                        cells[*at] = cell;
                    }
                }
                let tag = part.split_once('#').map_or("", |(tag, _)| tag);
                let named = named(&part, hour, asked, naming.needs_countries(), &facts.identities, shared).unwrap_or_else(|why| unnamed(tag, &why));
                for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
                    if let Some(at) = at {
                        cells[at] = cell;
                    }
                }
                return;
            }
            None => false,
        };
        let Some(country) = naming.country else { return };
        let named = match (country.row)(key) {
            Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
            Row::Resolved if by_country => self.country(country, key, cells, asked, &facts.identities, shared),
            Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
            Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
        };
        for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
            if let Some(at) = at {
                cells[at] = cell;
            }
        }
    }

    pub fn holds_no_country(&self, naming: &Naming, key: &str, cells: &[Cell], asked: i32, identities: &Identities) -> bool {
        let Some(country) = naming.country.filter(|country| matches!((country.row)(key), Row::Country | Row::Both)) else { return false };
        let part = match country.part {
            Part::Key => Some(key),
            Part::Last => key.rsplit('/').next(),
            Part::AfterColon => key.split_once(':').map(|(_, part)| part),
            Part::Cell(_) => self.part.and_then(|at| text_of(&cells[at])),
        };
        let hour = match country.hour {
            When::Asked => Some(asked),
            When::Cell(_) => self.hour.and_then(|at| hour_of(&cells[at])),
            When::AtMost(_) => self.hour.and_then(|at| hour_of(&cells[at])).map(|hour| hour.min(asked)),
        };
        part.zip(hour).is_some_and(|(part, hour)| vacant(part, hour, identities))
    }

    fn country(&self, country: Country, key: &str, cells: &[Cell], asked: i32, identities: &Identities, shared: Option<&dyn Shared>) -> [Cell; 3] {
        let part = match country.part {
            Part::Key => Some(key),
            Part::Last => key.rsplit('/').next(),
            Part::AfterColon => key.split_once(':').map(|(_, part)| part),
            Part::Cell(_) => self.part.and_then(|at| text_of(&cells[at])),
        };
        let Some(part) = part else { return unnamed("", UNPLACED) };
        let tag = part.split_once('#').map_or("", |(tag, _)| tag);
        let hour = match country.hour {
            When::Asked => Some(asked),
            When::Cell(_) => self.hour.and_then(|at| hour_of(&cells[at])),
            When::AtMost(_) => self.hour.and_then(|at| hour_of(&cells[at])).map(|hour| hour.min(asked)),
        };
        let Some(hour) = hour else { return unnamed(tag, "The hour this country is named at is not recorded in this row") };
        named(part, hour, asked, country.slots, identities, shared).unwrap_or_else(|why| unnamed(tag, &why))
    }
}

pub fn vacant(part: &str, hour: i32, identities: &Identities) -> bool {
    let Some((tag, rest)) = part.split_once('#').filter(|(tag, _)| !tag.is_empty()) else { return false };
    !rest.contains('@') && !identities.holds_country(tag, hour)
}

pub fn named(part: &str, hour: i32, asked: i32, slots: bool, identities: &Identities, shared: Option<&dyn Shared>) -> Result<[Cell; 3], String> {
    let Some((tag, rest)) = part.split_once('#') else { return Err(format!("{part} names no country")) };
    if tag.is_empty() && slots {
        if hour != asked {
            return Err(format!("Who held {part} at hour {hour} is not kept in this format"));
        }
        return shared.and_then(|shared| shared.cells(part)).ok_or_else(|| format!("No country holds {part} at this hour, so its name is not known"));
    }
    let at = match rest.split_once('@') {
        Some((_, last)) => last.split_once('.').map_or(last, |(last, _)| last).parse::<i32>().map_err(|_| format!("{part} names no hour"))?,
        None => hour,
    };
    Ok(identities.at(tag, at).cells())
}

#[cfg(test)]
mod tests {
    use dataset::{Identities, Identity};
    use widget_data::model::Cell;

    use super::{Shared, named, vacant};

    struct SharedThree;

    impl Shared for SharedThree {
        fn cells(&self, key: &str) -> Option<[Cell; 3]> {
            (key == "#3").then(|| Identity::unknown("ZZA", "Slot 3 holds ZZA and ZZB at this hour").cells())
        }
    }

    #[test]
    fn a_country_is_named_at_its_last_hour_once_departed_at_its_row_hour_while_held_and_a_shared_slot_only_at_the_hour_asked() {
        let mut identities = Identities::default();
        identities.known(0, 200);
        identities.push("ZZA", 0, Identity::unknown("ZZA", "before the rename"));
        identities.push("ZZA", 50, Identity::unknown("ZZA", "after the rename"));
        let early = identities.at("ZZA", 40).cells();
        let late = identities.at("ZZA", 100).cells();
        assert_ne!(early, late, "the fixture renames the country between the two hours");
        for key in ["ZZA#3@40", "ZZA#3@40.2"] {
            assert_eq!(named(key, 100, 100, true, &identities, None), Ok(early.clone()), "{key} is named at its last hour, whatever hour is asked");
        }
        for key in ["ZZA#3", "ZZA#3.1"] {
            assert_eq!(named(key, 100, 100, true, &identities, None), Ok(late.clone()), "{key} is named at the hour asked");
            assert_eq!(named(key, 40, 100, true, &identities, None), Ok(early.clone()), "{key} is named at its row's own hour");
        }
        assert_eq!(named("#3", 100, 100, true, &identities, Some(&SharedThree)), SharedThree.cells("#3").ok_or_else(String::new), "a shared slot at the hour asked is the countries table's row");
        assert!(named("#3", 40, 100, true, &identities, Some(&SharedThree)).is_err(), "who shared a slot at another hour is not in the form, so it is refused");
        assert!(named("#4", 100, 100, true, &identities, Some(&SharedThree)).is_err(), "a slot no country holds is refused, never guessed");
        assert_eq!(named("#7", 100, 100, false, &identities, None), Ok(identities.at("", 100).cells()), "where # numbers an identity, not a slot, the countries table is not read");
        assert!(named("ZZA#3@later", 100, 100, true, &identities, None).is_err(), "a departed key whose hour does not read is refused");
    }

    #[test]
    fn a_row_of_a_dynamic_slot_the_game_has_not_given_a_country_is_no_countrys_row() {
        let mut identities = Identities::default();
        identities.known(0, 200);
        identities.vacant("D06", 0);
        identities.push("D06", 50, Identity::unknown("D06", "a dynamic country"));
        assert!(vacant("D06#370", 40, &identities), "the placeholder at the hour asked holds no country");
        assert!(!vacant("D06#370", 100, &identities), "the dynamic country the game made there is a country");
        assert!(!vacant("D06#370@40", 100, &identities), "a departed row keeps its recorded totals, whatever tag an older form gave it");
        assert!(!vacant("ZZA#3", 100, &identities) && !vacant("#3", 100, &identities) && !vacant("no country", 100, &identities), "anything else is left to naming");
    }
}
