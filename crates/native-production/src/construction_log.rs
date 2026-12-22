use std::collections::HashSet;
use std::sync::Arc;

use dataset::definitions::{Building, Definitions};
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use replay_data::rows::{ConstructionProjectRow as P, TableId};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Fixed, Text, TextValue, Value};

pub static LOG: Descriptor = Descriptor {
    name: "production.construction-log",
    version: 7,
    title: "Construction log",
    shape: Shape::Log,
    key: "One occurrence for every construction project (a building or railway line in a construction queue, or one seen only through its output) the recording saw in a stretch, born at the hour it was first seen and amended as it changes, across a load too, by the game's construction line",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the project was created, else the hour the recording first read it").label("Date"),
        ColumnSpec::new("building", CellKind::Text, "The building the project builds or repairs, from the recording's own building definitions and localisation").label("Building"),
        ColumnSpec::new("building-art", CellKind::Art, "The building's own special icon from the recording's building definitions, else its icon_frame of the sprite the recorded interface gives production_building_line_entry's picture").label("Building Icon"),
        ColumnSpec::new("country", CellKind::Value, "The holder slot of the country whose queue holds the project, at the hour it was first seen: the column a view filters on").label("Country").indexed(),
        ColumnSpec::new("place", CellKind::Text, "The state the project builds in, or the states a railway runs between, named from the recording's own state definitions and localisation").label("Place"),
        ColumnSpec::new("levels", CellKind::Text, "Levels built or repaired out of the levels the project holds, as each daily advance completed them since the recording's start or the project's creation, whichever is later; a project in the queue also holds its remaining levels, and one that left holds the levels it left unbuilt. A recording made before levels were counted gives the levels its queue reads support").label("Levels"),
        ColumnSpec::new("factories", CellKind::Value, "Civilian factories on the project while it is in the queue").label("Factories"),
        ColumnSpec::new("status", CellKind::Text, "Building, repairing, waiting, observed, built, repaired, repaired and built, completed, removed or left the queue").label("Status"),
        ColumnSpec::new("ended", CellKind::Value, "The game hour the project left the queue, else the hour the recording first knew it had; empty while it is in the queue").label("Ended"),
        ColumnSpec::new("most-factories", CellKind::Value, "The most civilian factories one construction line takes, NProduction.MAX_CIV_FACTORIES_PER_LINE from the recording's own defines, while the project is in the queue; empty for a railway line with no factories, whose most the game does not settle until factories arrive").label("Most Factories"),
        ColumnSpec::new("cost", CellKind::Value, "The construction cost of one level, or of a railway's whole route (ConstructionProjects.cost over 100,000)").label("Cost"),
        ColumnSpec::new("construction-output", CellKind::Value, "Construction put into the project's new levels (construction_raw over 100,000) since the recording's start or the project's creation, whichever is later, across every session that read the project").label("Construction Output"),
        ColumnSpec::new("repair-output", CellKind::Value, "Construction put into repairing the project's levels (repair_raw over 100,000) since the recording's start or the project's creation, whichever is later, across every session that read the project; empty when no repair was made or begun").label("Repair Output"),
        ColumnSpec::new("route-provinces", CellKind::Value, "The provinces a railway line's route runs through, from the construction census; empty for a building").label("Provinces On Route"),
        ColumnSpec::new("railway-levels", CellKind::Text, "A railway line's level before and after, from the construction census; empty for a building or a level the census did not read").label("Railway Level"),
        ColumnSpec::new("railway", CellKind::Value, "1 for a railway line, 0 for a building").label("Railway"),
        ColumnSpec::new("building-key", CellKind::Text, "The building's token as the recording spells it, in ASCII lower case as the game matches tokens, the key a building-type filter matches; empty when the recording does not spell it").label("Building Token"),
        ColumnSpec::new("work", CellKind::Text, "new when the project builds new levels, repair when it repairs damaged ones, new+repair when it does both, from every read of it so far; empty while no read shows which").label("Work"),
        ColumnSpec::new("first-seen", CellKind::Value, "The game hour the recording first read the project in this stretch, the hour its occurrence was born").label("First Seen"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose ConstructionProjects is not complete, or whose holders are not known, is dark: the log places it as a gap and the count becomes a lower bound; a project that left the record while construction was not recorded keeps its figures and its status becomes not recorded. A project open when a session joins the one before it goes on in its own occurrence when the joining session reads the same construction line, whose id the game keeps across a save, and ends with its status not recorded when the joining session does not; a project open across hours no session recorded is logged again after them. A building, state or owner the recording does not name is not recorded with its reason; levels and factories the recording does not hold are not recorded",
};

pub const DATE: usize = 0;
pub const BUILDING: usize = 1;
pub const ART: usize = 2;
pub const COUNTRY: usize = 3;
pub const PLACE: usize = 4;
pub const LEVELS: usize = 5;
pub const FACTORIES: usize = 6;
pub const STATUS: usize = 7;
pub const ENDED: usize = 8;
pub(crate) const MOST_FACTORIES: usize = 9;
pub const COST: usize = 10;
pub(crate) const CONSTRUCTION_OUTPUT: usize = 11;
pub(crate) const REPAIR_OUTPUT: usize = 12;
pub(crate) const ROUTE_PROVINCES: usize = 13;
pub(crate) const RAILWAY_LEVELS: usize = 14;
pub const RAILWAY: usize = 15;
pub const BUILDING_KEY: usize = 16;
pub const WORK: usize = 17;
pub const FIRST_SEEN: usize = 18;
pub(crate) const NEW_WORK: &str = "new";
pub(crate) const REPAIR_WORK: &str = "repair";
pub(crate) const BOTH_WORK: &str = "new+repair";
const OUTPUT_DECIMALS: u8 = 5;
const LINE_ENTRY: &str = "production_building_line_entry";
const LINE_PICTURE: &str = "picture";

pub(crate) const BUILDING_NOW: &str = "Building";
pub const REPAIRING: &str = "Repairing";
pub const WAITING: &str = "Waiting";
pub const OBSERVED: &str = "Observed";
pub const BUILT: &str = "Built";
pub(crate) const REPAIRED: &str = "Repaired";
pub(crate) const REPAIRED_AND_BUILT: &str = "Repaired and built";
pub const COMPLETED: &str = "Completed";
pub const REMOVED: &str = "Removed";
pub const LEFT: &str = "Left the queue";

const NO_OWNER: &str = "This construction's owner was not recorded";
const NOT_HELD: &str = "This construction's country is not known at this hour";
const NO_BUILDING: &str = "Building type was not recorded";
const NO_PLACE: &str = "Construction place was not recorded";
const NO_LEVELS: &str = "Construction levels were not recorded at this hour";
const NO_FACTORIES: &str = "Assigned factories were not recorded";
const OUT_OF_QUEUE: &str = "No longer in queue";
const NO_STATUS: &str = "Construction status was not recorded at this hour";
const UNSEEN_END: &str = "This project ended while construction was not recorded";

const FIELDS: [&str; 30] = [
    "kind",
    "output_alone",
    "country",
    "building_type",
    "target_state",
    "to_state",
    "created_hour",
    "first_read",
    "earlier_unknown",
    "factories",
    "remaining",
    "repair_levels",
    "built",
    "repaired",
    "possible",
    "unaccounted_new",
    "unaccounted_repair",
    "end",
    "cost",
    "construction_raw",
    "repair_raw",
    "observed_since_creation",
    "route_provinces",
    "base_level",
    "target_level",
    "end_hour",
    "end_known_at",
    "census_read",
    "first_repair_tick",
    "left_unbuilt",
];
const PROJECTS: usize = HOLDER_TABLES.len();
const LEXICAL: usize = PROJECTS + 1;

const INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ConstructionProjects, columns: &FIELDS, keyed: false },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &LOG, inputs: &INPUTS, kind: Kind::Log, seed: Seed::BranchStart, open, stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["building", "place"])) };

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(ConstructionLog::new(facts))
}

fn missing(why: &str) -> Cell {
    Cell::Text(TextValue::NotRecorded(reason(why)))
}

fn words(text: &str) -> Cell {
    Text::new(text).map_or_else(|_| missing(NO_STATUS), |t| Cell::Text(TextValue::Known(t)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    done: i64,
    construction: i64,
    repair: i64,
}

impl Counts {
    fn plus(self, other: Self) -> Self {
        Self {
            done: self.done.saturating_add(other.done),
            construction: self.construction.saturating_add(other.construction),
            repair: self.repair.saturating_add(other.repair),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sessions {
    read: Option<i64>,
    earlier: Counts,
    last: Counts,
}

#[derive(Clone, PartialEq)]
struct Project {
    born: i32,
    cells: Vec<Cell>,
    named: Option<NameKey>,
    sessions: Sessions,
}

const SCALARS: u8 = handover::OWN;
const OPEN: u8 = handover::OWN + 1;

fn put_counts(counts: &Counts, w: &mut Writer) {
    for value in [counts.done, counts.construction, counts.repair] {
        w.i64(value);
    }
}

fn counts_of(r: &mut Reader<'_>) -> Result<Counts, CodecError> {
    Ok(Counts { done: r.i64()?, construction: r.i64()?, repair: r.i64()? })
}

fn put_project(project: &Project, w: &mut Writer) {
    w.i64(i64::from(project.born));
    w.list(&project.cells, |w, cell| cell.encode(w));
    w.opt(&project.named, |w, key| key.put(w));
    w.opt(&project.sessions.read, |w, read| w.i64(*read));
    put_counts(&project.sessions.earlier, w);
    put_counts(&project.sessions.last, w);
}

fn project_of(r: &mut Reader<'_>) -> Result<Project, CodecError> {
    let born = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
    let (cells, named) = (r.list(Cell::decode)?, r.opt(NameKey::take)?);
    let sessions = Sessions { read: r.opt(|r| r.i64())?, earlier: counts_of(r)?, last: counts_of(r)? };
    Ok(Project { born, cells, named, sessions })
}

const NONE: u8 = 0;
const NO_TOKEN: u8 = 1;
const UNREAD: u8 = 2;
const NOT_UTF8: u8 = 3;
const UNSPELLED: u8 = 4;

pub(crate) fn building_art(definitions: &Definitions, spelling: &str, building: &Building) -> Cell {
    let strip = || definitions.gui_icon_sprite(LINE_ENTRY, LINE_PICTURE).ok().flatten().filter(|sprite| !sprite.is_empty());
    match (building.special_icon.as_deref(), building.icon_frame) {
        (Some(sprite), _) => Cell::Art(dataset::art::sprite(sprite, spelling)),
        (None, Some(frame)) => strip().map_or(Cell::Empty, |sprite| Cell::Art(dataset::art::sprite_frame(&sprite, frame, spelling))),
        (None, None) => Cell::Empty,
    }
}

fn building_cells(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<(Cell, Cell)> {
    let spelling = match key.list() {
        [NameKey::Spelling(spelling)] => spelling,
        [NameKey::Code(NO_TOKEN)] => return Some((missing(NO_BUILDING), Cell::Empty)),
        [NameKey::Code(UNREAD), NameKey::Recorded(why)] => return Some((missing(why), Cell::Empty)),
        [NameKey::Code(NOT_UTF8)] => return Some((missing("This building's name could not be read from the recording"), Cell::Empty)),
        [NameKey::Code(UNSPELLED), NameKey::Id(_)] => return Some((missing("This building's name was not recorded"), Cell::Empty)),
        _ => return None,
    };
    Some(match definitions.building(spelling) {
        Ok(Some(building)) => (Cell::Text(names.text(&building.name_key)), building_art(definitions, spelling, &building)),
        Ok(None) => (Cell::Text(names.text(spelling)), Cell::Empty),
        Err(why) => (missing(&why), Cell::Empty),
    })
}

fn state_text(names: &Names, definitions: &Definitions, id: Option<i64>) -> Option<TextValue> {
    let id = u32::try_from(id?).ok().filter(|&id| id != 0)?;
    Some(match definitions.state(id) {
        Ok(Some(state)) => match state.name_key {
            Ok(key) => names.text(&key),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        },
        Ok(None) => TextValue::NotRecorded(reason("This state is not in the recording's game content")),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    })
}

fn id_key(id: Option<i64>) -> NameKey {
    id.map_or(NameKey::Code(NONE), |id| NameKey::Id(id as u64))
}

fn id_of(key: &NameKey) -> Option<Option<i64>> {
    match key {
        NameKey::Code(NONE) => Some(None),
        NameKey::Id(id) => Some(Some(*id as i64)),
        _ => None,
    }
}

fn place_cell(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<Cell> {
    let [from, to, NameKey::Code(railway)] = key.list() else { return None };
    let from = state_text(names, definitions, id_of(from)?);
    let to = state_text(names, definitions, id_of(to)?);
    Some(match (from, to) {
        (Some(from), Some(to)) if *railway != 0 && from != to => match (from.text(), to.text()) {
            (Some(a), Some(b)) => Text::new(format!("{} \u{2013} {}", a.as_str(), b.as_str())).map_or(Cell::Text(from), |t| Cell::Text(TextValue::Known(t))),
            (None, _) => Cell::Text(from),
            (_, None) => Cell::Text(to),
        },
        (Some(from), _) => Cell::Text(from),
        (None, Some(to)) => Cell::Text(to),
        (None, None) => missing(NO_PLACE),
    })
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [building, place] = key?.list() else { return None };
    let (building, art) = building_cells(&facts.names, &facts.definitions, building)?;
    Some(Named::Cells(vec![building, art, place_cell(&facts.names, &facts.definitions, place)?]))
}

pub(crate) struct ConstructionLog {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    holding: Holding,
    most_factories: Option<i64>,
    columns: [usize; 30],
    literal: usize,
    open: Kept<u64, Project>,
    stale: bool,
    told: Scalars,
    keyed: Keyed,
}

impl ConstructionLog {
    fn new(facts: &Facts) -> Self {
        ConstructionLog {
            out: LogOut::new(&LOG),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            holding: Holding::default(),
            most_factories: facts.definitions.define_i32("NProduction", "MAX_CIV_FACTORIES_PER_LINE").ok().filter(|&most| most > 0).map(i64::from),
            columns: FIELDS.map(|name| fold::column(TableId::ConstructionProjects, name)),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            open: Kept::new(),
            stale: true,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        for (&id, project) in self.open.iter() {
            self.out.close(project.born, id);
        }
        self.open.clear();
        self.stale = true;
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.stale))
    }

    fn number(&self, rows: &In<'_>, field: usize, row: u32) -> Option<i64> {
        rows.number(self.columns[field], row)
    }

    fn building_key(&self, lexical: &In<'_>, token: Option<i64>) -> NameKey {
        let Some(token) = token.and_then(|t| u32::try_from(t).ok()) else { return NameKey::Code(NO_TOKEN) };
        if !lexical.complete() {
            return NameKey::List(vec![NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(lexical.refusal().as_str()))]);
        }
        match lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|t| !t.is_empty()).map(std::str::from_utf8) {
            Some(Ok(spelling)) => NameKey::Spelling(Arc::from(spelling)),
            Some(Err(_)) => NameKey::Code(NOT_UTF8),
            None => NameKey::List(vec![NameKey::Code(UNSPELLED), NameKey::Id(u64::from(token))]),
        }
    }

    fn place_key(&self, rows: &In<'_>, row: u32) -> NameKey {
        let railway = self.number(rows, 0, row) == Some(i64::from(P::RAILWAY));
        NameKey::List(vec![id_key(self.number(rows, 4, row)), id_key(self.number(rows, 5, row)), NameKey::Code(u8::from(railway))])
    }

    fn level_counts(&self, rows: &In<'_>, row: u32, live: bool) -> Option<(i64, i64)> {
        let n = |field| self.number(rows, field, row).unwrap_or(0).max(0);
        let left = if live {
            let (remaining, repairs) = (self.number(rows, 10, row)?, self.number(rows, 11, row)?);
            remaining.max(0) + repairs.max(0)
        } else {
            0
        };
        let (done, unknown) = (n(12) + n(13), n(15) + n(16));
        let removed = self.number(rows, 17, row) == Some(i64::from(P::REMOVED));
        Some(match self.number(rows, 29, row) {
            Some(unbuilt) => (done, done + left + if live { 0 } else { unbuilt.max(0) }),
            None if removed => (done, done + unknown + left),
            None => (done + unknown, done + unknown + left),
        })
    }

    fn levels(levels: Option<(i64, i64)>, earlier: i64) -> Cell {
        let Some((done, total)) = levels else { return missing(NO_LEVELS) };
        let (done, total) = (done + earlier, total + earlier);
        words(&format!("{done} / {total} {}", if total == 1 { "level" } else { "levels" }))
    }

    fn sessions(&self, rows: &In<'_>, row: u32, live: bool, held: Option<Sessions>) -> Sessions {
        let read = self.number(rows, 7, row);
        let raw = |field| self.number(rows, field, row).unwrap_or(0);
        let last = Counts { done: self.level_counts(rows, row, live).map_or(0, |(done, _)| done), construction: raw(19), repair: raw(20) };
        let earlier = match held {
            Some(held) if held.read.is_some() && held.read != read => held.earlier.plus(held.last),
            Some(held) => held.earlier,
            None => Counts::default(),
        };
        Sessions { read, earlier, last }
    }

    fn status(&self, rows: &In<'_>, row: u32) -> Cell {
        let end = self.number(rows, 17, row).and_then(|e| u8::try_from(e).ok()).unwrap_or(P::OPEN);
        let alone = self.number(rows, 1, row) == Some(1);
        let n = |field| self.number(rows, field, row).unwrap_or(0);
        match end {
            P::OPEN => match self.number(rows, 9, row) {
                Some(factories) if factories <= 0 => words(WAITING),
                Some(_) if n(11) > 0 => words(REPAIRING),
                Some(_) => words(BUILDING_NOW),
                None if alone => words(OBSERVED),
                None => missing(NO_STATUS),
            },
            P::FINISHED if alone => words(COMPLETED),
            P::FINISHED => words(match (n(13) > 0, n(12) > 0) {
                (true, true) => REPAIRED_AND_BUILT,
                (true, false) => REPAIRED,
                (false, true) => BUILT,
                (false, false) => COMPLETED,
            }),
            P::REMOVED => words(REMOVED),
            _ => words(LEFT),
        }
    }

    fn work(&self, rows: &In<'_>, row: u32, held: Option<&Cell>) -> Cell {
        let n = |field| self.number(rows, field, row).unwrap_or(0) > 0;
        let (held_new, held_repair) = match held {
            Some(Cell::Key(key)) => (key.as_str() != REPAIR_WORK, key.as_str() != NEW_WORK),
            _ => (false, false),
        };
        let new = held_new || [10, 12, 15, 19].into_iter().any(n);
        let repair = held_repair || [11, 13, 16, 20].into_iter().any(n) || self.number(rows, 28, row).is_some();
        match (new, repair) {
            (true, true) => Cell::Key(RowKey::new(BOTH_WORK)),
            (true, false) => Cell::Key(RowKey::new(NEW_WORK)),
            (false, true) => Cell::Key(RowKey::new(REPAIR_WORK)),
            (false, false) => Cell::Empty,
        }
    }

    fn cells(&self, rows: &In<'_>, lexical: &In<'_>, row: u32, owner: Cell, earlier: Counts, born: i32, held: Option<&Project>) -> (Vec<Cell>, NameKey) {
        let live = self.number(rows, 17, row).is_none_or(|e| e == i64::from(P::OPEN));
        let date = self.number(rows, 6, row).or_else(|| self.number(rows, 7, row)).map_or_else(|| missing("The project's start was not recorded"), Cell::Int);
        let building_key = self.building_key(lexical, self.number(rows, 3, row));
        let place_key = self.place_key(rows, row);
        let named = held.and_then(|project| match project.named.as_ref()?.list() {
            [building, place] => Some((&project.cells, *building == building_key, *place == place_key)),
            _ => None,
        });
        let (building, art) = match named {
            Some((cells, true, _)) => (cells[BUILDING].clone(), cells[ART].clone()),
            _ => building_cells(&self.names, &self.definitions, &building_key).unwrap_or((missing(NO_BUILDING), Cell::Empty)),
        };
        let place = match named {
            Some((cells, _, true)) => cells[PLACE].clone(),
            _ => place_cell(&self.names, &self.definitions, &place_key).unwrap_or_else(|| missing(NO_PLACE)),
        };
        let factories = match (live, self.number(rows, 9, row)) {
            (false, _) => Cell::Value(Value::NotApplicable(reason(OUT_OF_QUEUE))),
            (true, Some(count)) => Cell::Int(count),
            (true, None) => Cell::Value(Value::NotRecorded(reason(NO_FACTORIES))),
        };
        let levels = Self::levels(self.level_counts(rows, row, live), earlier.done);
        let mut cells = vec![date, building, art, owner, place, levels, factories, self.status(rows, row)];
        cells.extend(self.facts(rows, row, live, earlier));
        cells.push(match &building_key {
            NameKey::Spelling(spelling) => Cell::Key(RowKey::new(spelling.to_ascii_lowercase())),
            _ => Cell::Empty,
        });
        cells.push(self.work(rows, row, held.and_then(|project| project.cells.get(WORK))));
        cells.push(Cell::Int(i64::from(born)));
        (cells, NameKey::List(vec![building_key, place_key]))
    }

    fn facts(&self, rows: &In<'_>, row: u32, live: bool, earlier: Counts) -> [Cell; 8] {
        let n = |field| self.number(rows, field, row);
        let output = |raw: Option<i64>, earlier: i64| {
            let total = match raw {
                Some(raw) => Some(raw.saturating_add(earlier)),
                None => (earlier != 0).then_some(earlier),
            };
            total.and_then(|raw| Fixed::from_i64(raw, OUTPUT_DECIMALS).ok()).map_or(Cell::Empty, |amount| Cell::Value(Value::known(amount)))
        };
        let railway = n(0) == Some(i64::from(P::RAILWAY));
        let ended = if live { None } else { n(25).or_else(|| n(26)) };
        let most = match (live, railway, n(9)) {
            (false, ..) | (true, true, Some(..=0) | None) => None,
            _ => self.most_factories,
        };
        let census = n(27).is_some();
        let levels = match (railway && census, n(23), n(24)) {
            (true, Some(from), Some(to)) => words(&format!("{from} \u{2192} {to}")),
            _ => Cell::Empty,
        };
        [
            ended.map_or(Cell::Empty, Cell::Int),
            most.map_or(Cell::Empty, Cell::Int),
            n(18).and_then(|raw| Fixed::from_i64(raw, OUTPUT_DECIMALS).ok()).map_or(Cell::Empty, |cost| Cell::Value(Value::known(cost))),
            output(n(19), earlier.construction),
            output(n(20).filter(|&raw| raw != 0 || n(28).is_some()), earlier.repair),
            n(22).filter(|_| railway && census).map_or(Cell::Empty, Cell::Int),
            levels,
            Cell::Int(i64::from(railway)),
        ]
    }

    fn owner(&self, rows: &In<'_>, row: u32) -> (Cell, Option<u64>) {
        let id = self.number(rows, 2, row).and_then(|c| u32::try_from(c).ok()).filter(|&c| c != 0);
        let Some(id) = id else { return (missing(NO_OWNER), None) };
        match self.holding.slots_of_id(id).find(|&slot| self.holding.held(slot)) {
            Some(slot) => (Cell::Int(i64::from(slot)), Some(u64::from(slot))),
            None => (missing(NOT_HELD), None),
        }
    }

    fn unseen(&mut self, present: &HashSet<u64>) {
        let mut gone: Vec<u64> = self.open.keys().filter(|id| !present.contains(id)).copied().collect();
        gone.sort_unstable();
        for id in gone {
            let Some(mut project) = self.open.remove(&id) else { continue };
            let born = project.born;
            if self.stale {
                project.cells[STATUS] = missing(UNSEEN_END);
                if let Cell::Value(Value::Known(_)) | Cell::Int(_) = project.cells[FACTORIES] {
                    project.cells[FACTORIES] = Cell::Value(Value::NotApplicable(reason(OUT_OF_QUEUE)));
                }
                project.cells[MOST_FACTORIES] = Cell::Empty;
                self.out.amend(Amendment { index: Vec::new(), born, id, cells: project.cells, children: Vec::new() });
            }
            self.out.close(born, id);
        }
    }
}

impl Stream for ConstructionLog {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.out.begin(at.hour);
        if at.fresh {
            self.holding = Holding::default();
            self.stale = true;
        }
        self.holding.update(&at.input(0), &at.input(1));
        let rows = at.input(PROJECTS);
        let refused = self.holding.refused().cloned().or_else(|| (!rows.complete()).then(|| rows.refusal()));
        if let Some(_) = refused {
            self.stale = true;
            self.out.dark(Dark::Blind(Arc::from("Construction projects are not known at this hour".to_owned())));
            return;
        }
        self.out.lit();
        let lexical = at.input(LEXICAL);
        let whole = (rows.whole && !rows.resumed) || self.stale;
        let mut listed = if whole { rows.rows() } else { rows.touched() };
        listed.sort_unstable_by_key(|&(_, key)| key);
        if whole {
            let present: HashSet<u64> = listed.iter().map(|&(_, key)| key as u64).collect();
            self.unseen(&present);
        } else {
            for &(_, key) in rows.deleted() {
                if let Some(project) = self.open.remove(&(key as u64)) {
                    self.out.close(project.born, key as u64);
                }
            }
        }
        self.stale = false;
        for (row, key) in listed {
            let id = key as u64;
            let live = self.number(&rows, 17, row).is_none_or(|e| e == i64::from(P::OPEN));
            match self.open.get(&id) {
                Some(project) => {
                    let sessions = self.sessions(&rows, row, live, Some(project.sessions));
                    let (cells, named) = self.cells(&rows, &lexical, row, project.cells[COUNTRY].clone(), sessions.earlier, project.born, Some(project));
                    if cells != project.cells || project.named.as_ref() != Some(&named) || sessions != project.sessions {
                        let born = project.born;
                        if cells != project.cells || project.named.as_ref() != Some(&named) {
                            self.keyed.set(&RowKey::new(id.to_string()), named.clone());
                            self.out.amend(Amendment { index: Vec::new(), born, id, cells: cells.clone(), children: Vec::new() });
                        }
                        self.open.insert(id, Project { born, cells, named: Some(named), sessions });
                    }
                }
                None => {
                    let (owner, slot) = self.owner(&rows, row);
                    let sessions = self.sessions(&rows, row, live, None);
                    let (cells, named) = self.cells(&rows, &lexical, row, owner, sessions.earlier, at.hour, None);
                    let index = slot.map(|slot| vec![(COUNTRY as u8, slot)]).unwrap_or_default();
                    self.keyed.set(&RowKey::new(id.to_string()), named.clone());
                    self.out.born(Birth { id, index, cells: cells.clone(), children: Vec::new() });
                    self.open.insert(id, Project { born: at.hour, cells, named: Some(named), sessions });
                }
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.open.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out) && self.open.export(OPEN, out, put_project)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, OPEN])?;
        let bytes = handover::scalars(records, SCALARS, "the construction log's loose fields are not one record")?;
        self.stale = handover::read("construction log's fields", bytes, |r| r.bool())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.open.import(OPEN, records, project_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let open = self.open.changed(OPEN, out, put_project);
        scalars && log && open
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }

    fn next_wake(&self) -> Option<i32> {
        if self.stale { Some(i32::MIN) } else { None }
    }
}
