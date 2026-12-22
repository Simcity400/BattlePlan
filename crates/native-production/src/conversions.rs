use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::campaign::Start;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, categories};
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seam, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, label, reason};
use dataset::uncounted::Uncounted;
use replay_data::rows::{ConversionSource, OutputPurpose, TableId};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, TextValue, Value};

use crate::organisations::spell_token;
use crate::spending::{DEFINITIONS_INPUT, stirred};
use crate::tree::ic;

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country converting, as world.countries shows it").label("Country");
pub const TYPE: ColumnSpec = ColumnSpec::new("type", CellKind::Text, "The equipment type of the design converted to, by its archetype, as production.spending groups it").label("Type");
pub const FROM: ColumnSpec = ColumnSpec::new("from", CellKind::Text, "The design converted from: the first of the line's ordered conversion sources when each tick ran").label("Converted From");
pub const FROM_ART: ColumnSpec = ColumnSpec::new("from-art", CellKind::Art, "The icon of the design converted from, drawn from the installed game");
pub const TO: ColumnSpec = ColumnSpec::new("to", CellKind::Text, "The design converted to, the line's own design").label("Converted To");
pub const TO_ART: ColumnSpec = ColumnSpec::new("to-art", CellKind::Art, "The icon of the design converted to, drawn from the installed game");
pub const SPENT: ColumnSpec = ColumnSpec::new("ic", CellKind::Value, "IC the line spent converting from this design, ProductionLineOutput.spent_raw of its Converted rows with this source, five decimals").label("IC").unit("IC").decimals(5);
pub const UNITS: ColumnSpec = ColumnSpec::new("units", CellKind::Value, "Units the line delivered converting from this design, ProductionLineOutput.units of the same rows").label("Converted");
pub const FACTORIES: ColumnSpec = ColumnSpec::new("factories", CellKind::Value, "On the line's current source, the military factories working the line now (ProductionLines.active_factories); not applicable on an earlier source or an ended line").label("Factories").unit("Factories");

pub const COLUMNS: [ColumnSpec; 13] = [COUNTRY, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, TYPE, FROM, FROM_ART, TO, TO_ART, SPENT, UNITS, FACTORIES];

pub(crate) static CONVERSIONS: Descriptor = Descriptor {
    name: "production.conversions",
    version: 9,
    title: "Equipment conversions",
    shape: Shape::Table,
    key: "TAG#slot/t<archetype token>/v<design converted to>/l<line handle>/<source> for each design a line of the country converted from since the branch began, where <source> is v<design converted from>, none when the line had no equipment in stock to convert from, or unread when the recording does not name it; the type and design parts match production.spending's keys",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryLinks is not known. Rows are kept from the branch's start, after their line ends. While ProductionLineOutput is not complete the rows hold their last reading and the table says why. A source the recording does not name, including every source in a recording made before ProductionLineConversions, is not recorded with its reason, and its line's conversions are one row. IC the recording does not hold is not recorded; A line counted from its creation, by its output of any purpose, or from the campaign's first hour (Campaign.start, or NGame.START_DATE in a recording made before that was recorded or whose start the collector refused) misses nothing; IC counted only since an observation began after that is at least its amount, with that date. Units with an inexact history are not recorded. A line living through hours the fold could not count (hours no session read, or the hour of a load whose run was not handed its parent's reading of it) counts its IC and units as at least what was recorded, naming those hours. A line whose country has no recorded link, or no slot holds it, is counted as not placed",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const ARCHETYPES: usize = FIRST + designs::INPUTS.len();
const OUTPUT: usize = ARCHETYPES + 1;
const SOURCES: usize = ARCHETYPES + 2;
const LINES: usize = ARCHETYPES + 3;
const CAMPAIGN: usize = ARCHETYPES + 4;

const OUTPUT_FIELDS: [&str; 9] = ["country", "variant", "units", "since_hour", "exact", "spent_raw", "purpose", "ended", "observed_since_creation"];
const SOURCE_FIELDS: [&str; 3] = ["source", "state", "latest_hour"];

pub static DATASET: Dataset = Dataset {
    descriptor: &CONVERSIONS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        designs::INPUTS[0],
        designs::INPUTS[1],
        designs::INPUTS[2],
        designs::INPUTS[3],
        designs::INPUTS[4],
        designs::INPUTS[5],
        designs::INPUTS[6],
        designs::INPUTS[7],
        designs::INPUTS[8],
        designs::INPUTS[9],
        designs::INPUTS[10],
        designs::INPUTS[11],
        DEFINITIONS_INPUT,
        Input { table: TableId::ProductionLineOutput, columns: &OUTPUT_FIELDS, keyed: true },
        Input { table: TableId::ProductionLineConversions, columns: &SOURCE_FIELDS, keyed: true },
        Input { table: TableId::ProductionLines, columns: &["active_factories"], keyed: true },
        dataset::campaign::INPUT,
    ],
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Points, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["factory", "category", "category-key", "type", "from", "to"])),
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(Conversions::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some conversion lines are not listed because their country is not known at this hour";
pub const NO_SPENDING: &str = "Spending was not recorded";
pub const INEXACT: &str = "Inexact output history";
pub const ENDED: &str = "The line has ended";
pub const EARLIER: &str = "Shown on the line's current source";
pub const NO_ROW: &str = "This conversion's output was not recorded";
pub(crate) const SOURCES_PREDATE: &str = "This part of the recording was made before the recorder kept a conversion's source design";
const TOO_LARGE: &str = "The figure is too large to show";
const TYPE_MISSING: &str = "Equipment type not recorded";
const TYPE_UNNAMED: &str = "This equipment type's name was not recorded";
const UNNAMED: &str = "This recording does not hold the name of this conversion's design or type";

const RUNS: u8 = handover::OWN;
const SCALARS: u8 = handover::OWN + 1;
const LINES_SEEN: u8 = handover::OWN + 2;
const UNCOUNTED: u8 = handover::OWN + 3;
const START: u8 = UNCOUNTED + Uncounted::PARTS;

const DESIGN: u8 = 0;
const NO_STOCK: u8 = 1;
const UNREAD: u8 = 2;
const TYPE_SPELT: u8 = 0;
const TYPE_REFUSED: u8 = 1;

pub const NAMED_COLUMNS: [&str; 9] = ["factory", "category", "category-art", "category-key", "type", "from", "from-art", "to", "to-art"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Design(u64),
    NoStock,
    Unread,
}

impl Source {
    fn key(self) -> String {
        match self {
            Self::Design(design) => format!("v{design}"),
            Self::NoStock => "none".to_owned(),
            Self::Unread => "unread".to_owned(),
        }
    }

    fn id(self) -> (u8, u64) {
        match self {
            Self::Design(design) => (DESIGN, design),
            Self::NoStock => (NO_STOCK, 0),
            Self::Unread => (UNREAD, 0),
        }
    }

    fn of(code: u8, design: u64) -> Result<Source, CodecError> {
        match code {
            DESIGN => Ok(Self::Design(design)),
            NO_STOCK => Ok(Self::NoStock),
            UNREAD => Ok(Self::Unread),
            other => Err(CodecError::BadTag(other)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    country: u32,
    target: u64,
    units: Option<i64>,
    spent: Option<i64>,
    exact: bool,
    source: Source,
    unread: Option<Arc<str>>,
    latest: i32,
    ended: bool,
    ended_at: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    since: i32,
    whole: bool,
}

fn put_seen(seen: &Seen, w: &mut Writer) {
    w.i64(i64::from(seen.since));
    w.bool(seen.whole);
}

fn seen_of(r: &mut Reader<'_>) -> Result<Seen, CodecError> {
    Ok(Seen { since: i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?, whole: r.bool()? })
}

fn put_run(run: &Run, w: &mut Writer) {
    let (code, design) = run.source.id();
    w.u64(u64::from(run.country));
    w.u64(run.target);
    w.opt(&run.units, |w, v| w.i64(*v));
    w.opt(&run.spent, |w, v| w.i64(*v));
    w.bool(run.exact);
    w.u8(code);
    w.u64(design);
    w.opt(&run.unread, |w, why| w.str(why));
    w.i64(i64::from(run.latest));
    w.bool(run.ended);
    w.opt(&run.ended_at, |w, hour| w.i64(i64::from(*hour)));
}

fn run_of(r: &mut Reader<'_>) -> Result<Run, CodecError> {
    let country = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    let target = r.u64()?;
    let (units, spent, exact) = (r.opt(|r| r.i64())?, r.opt(|r| r.i64())?, r.bool()?);
    let source = Source::of(r.u8()?, r.u64()?)?;
    let unread = r.opt(|r| r.str())?;
    let latest = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
    let ended = r.bool()?;
    let ended_at = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
    Ok(Run { country, target, units, spent, exact, source, unread, latest, ended, ended_at })
}

#[derive(Default)]
struct Sum {
    units: Option<i128>,
    spent: Option<i128>,
    exact: bool,
    since: i32,
    ended: bool,
    ended_at: Option<i32>,
    unread: Option<Arc<str>>,
}

struct Cols {
    archetype: usize,
    literal: usize,
    country: usize,
    variant: usize,
    units: usize,
    since: usize,
    exact: usize,
    spent: usize,
    purpose: usize,
    ended: usize,
    observed: usize,
    source: usize,
    state: usize,
    latest: usize,
    active: usize,
}

pub struct Conversions {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    shown: Shown<(u32, u64, u64, u8, u64)>,
    runs: Kept<(i32, u64, u32), Run>,
    seen: Kept<u64, Seen>,
    uncounted: Uncounted,
    keyed: Keyed,
    named: HashMap<NameKey, Vec<Cell>>,
    cols: Cols,
    start: Start,
    stale: Option<String>,
    refused: bool,
    told: Scalars,
    used: Used,
}

#[derive(Default)]
struct Used {
    lines: HashSet<u64>,
    designs: HashSet<u64>,
    types: HashSet<u32>,
}

fn moved_among(input: &In<'_>, used: impl Fn(u128) -> bool) -> bool {
    input.whole || input.moved || (!input.quiet() && input.touched().into_iter().chain(input.deleted().iter().copied()).any(|(_, key)| used(key)))
}

fn type_key(lexical: &In<'_>, literal: usize, token: u32) -> NameKey {
    let refused = |why: &str| NameKey::List(vec![NameKey::Code(TYPE_REFUSED), NameKey::Recorded(Arc::from(why))]);
    if token == 0 {
        return refused(TYPE_MISSING);
    }
    match spell_token(lexical, literal, token) {
        Ok(Some(spelled)) => NameKey::List(vec![NameKey::Code(TYPE_SPELT), NameKey::Spelling(Arc::from(spelled))]),
        Ok(None) => refused(TYPE_UNNAMED),
        Err(why) => refused(&why),
    }
}

fn from_key(source: Source, design: Option<NameKey>, unread: Option<&str>) -> NameKey {
    match (source, design) {
        (Source::Design(_), Some(design)) => design,
        (Source::NoStock, _) => NameKey::Code(NO_STOCK),
        _ => NameKey::List(vec![NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(unread.unwrap_or(ConversionSource::UNREADABLE)))]),
    }
}

fn name_cells(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<Vec<Cell>> {
    let [to, from, kind] = key.list() else { return None };
    let to = designs::design_of_key(names, definitions, to)?;
    let (from, from_art) = match (from, from.list()) {
        (NameKey::Code(NO_STOCK), _) => (Cell::Text(TextValue::NotApplicable(reason(ConversionSource::NO_STOCK))), Cell::Empty),
        (_, [NameKey::Code(UNREAD), NameKey::Recorded(why)]) => (Cell::Text(TextValue::NotRecorded(reason(why))), Cell::Empty),
        (design, _) => {
            let design = designs::design_of_key(names, definitions, design)?;
            (design.name_cell(), design.art_cell())
        }
    };
    let kind = match kind.list() {
        [NameKey::Code(TYPE_SPELT), NameKey::Spelling(spelling)] => names.text(spelling),
        [NameKey::Code(TYPE_REFUSED), NameKey::Recorded(why)] => TextValue::NotRecorded(reason(why)),
        _ => return None,
    };
    let mut cells = Vec::with_capacity(NAMED_COLUMNS.len());
    cells.extend(to.category_cells(names));
    cells.extend([Cell::Text(kind), from, from_art, to.name_cell(), to.art_cell()]);
    Some(cells)
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    name_cells(&facts.names, &facts.definitions, key?).map(Named::Cells)
}

fn unnamed_cells() -> Vec<Cell> {
    NAMED_COLUMNS
        .iter()
        .map(|key| match COLUMNS.iter().find(|spec| spec.key == *key).map(|spec| spec.kind) {
            Some(CellKind::Text) => Cell::Text(TextValue::NotRecorded(reason(UNNAMED))),
            _ => Cell::Empty,
        })
        .collect()
}

impl Conversions {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let c = fold::column;
        let columns = COLUMNS.iter().map(|spec| match spec.key {
            "ic" => Column::new(spec.key, spec.label).format(Format::Number(NumberFormat::new(2).unit("IC"))),
            "units" | "factories" => Column::new(spec.key, spec.label).format(Format::Integer),
            _ => Column::new(spec.key, spec.label),
        });
        Self {
            start: Start::new(&definitions),
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            shown: Shown::new(columns.collect()),
            runs: Kept::new(),
            seen: Kept::new(),
            uncounted: Uncounted::new(),
            keyed: Keyed::default(),
            named: HashMap::new(),
            cols: Cols {
                archetype: c(TableId::VariantDefinitions, "archetype_token"),
                literal: c(TableId::LexicalTokens, "literal"),
                country: c(TableId::ProductionLineOutput, "country"),
                variant: c(TableId::ProductionLineOutput, "variant"),
                units: c(TableId::ProductionLineOutput, "units"),
                since: c(TableId::ProductionLineOutput, "since_hour"),
                exact: c(TableId::ProductionLineOutput, "exact"),
                spent: c(TableId::ProductionLineOutput, "spent_raw"),
                purpose: c(TableId::ProductionLineOutput, "purpose"),
                ended: c(TableId::ProductionLineOutput, "ended"),
                observed: c(TableId::ProductionLineOutput, "observed_since_creation"),
                source: c(TableId::ProductionLineConversions, "source"),
                state: c(TableId::ProductionLineConversions, "state"),
                latest: c(TableId::ProductionLineConversions, "latest_hour"),
                active: c(TableId::ProductionLines, "active_factories"),
            },
            stale: None,
            refused: false,
            told: Scalars::default(),
            used: Used::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.opt(&self.stale, |w, why| w.str(why));
            w.bool(self.refused);
        })
    }

    fn settle_kept(&mut self) {
        self.runs.settle();
        self.seen.settle();
        self.uncounted.settle();
        self.keyed.settle();
    }

    fn read(&mut self, at: &Hour<'_>) {
        let (output, sources) = (at.input(OUTPUT), at.input(SOURCES));
        if !output.complete() {
            self.stale = Some(String::from("Conversions are shown as last read"));
            return;
        }
        self.stale = None;
        let unread: Option<Arc<str>> = (!sources.complete()).then(|| Arc::from(if sources.never_recorded() { SOURCES_PREDATE.to_owned() } else { sources.refusal().to_string() }));
        let c = &self.cols;
        let mut read = Vec::new();
        let mut seen: BTreeMap<u64, Seen> = BTreeMap::new();
        for (row, key) in output.rows() {
            let (line, ordinal) = ((key >> 32) as u64, key as u32);
            let Some(since) = output.number(c.since, row).and_then(|since| i32::try_from(since).ok()) else { continue };
            let whole = self.start.began_by(i64::from(since)) || output.number(c.observed, row).is_some_and(|v| v != 0);
            let earliest = seen.entry(line).or_insert_with(|| self.seen.get(&line).copied().unwrap_or(Seen { since, whole }));
            if since < earliest.since {
                *earliest = Seen { since, whole };
            }
            if output.number(c.purpose, row) != Some(i64::from(OutputPurpose::Converted.raw())) {
                continue;
            }
            let found = if unread.is_none() { sources.find(key) } else { None };
            let state = found.and_then(|slot| sources.number(c.state, slot)).and_then(|raw| u8::try_from(raw).ok()).and_then(ConversionSource::from_raw);
            let (source, why) = match (unread.as_ref(), state) {
                (Some(why), _) => (Source::Unread, Some(Arc::clone(why))),
                (None, Some(ConversionSource::Design)) => (Source::Design(found.and_then(|slot| sources.number(c.source, slot)).map_or(0, |v| v as u64)), None),
                (None, Some(ConversionSource::NoStock)) => (Source::NoStock, None),
                (None, Some(state)) => (Source::Unread, state.refusal().map(Arc::from)),
                (None, None) => (Source::Unread, Some(Arc::from(NO_ROW))),
            };
            let latest = found.and_then(|slot| sources.number(c.latest, slot)).and_then(|h| i32::try_from(h).ok()).unwrap_or(since);
            let ended = output.number(c.ended, row).is_some_and(|v| v != 0);
            let ended_at = self.runs.get(&(since, line, ordinal)).and_then(|run| run.ended_at).or_else(|| ended.then_some(at.hour));
            let run = Run {
                country: output.number(c.country, row).map_or(0, |v| v as u32),
                target: output.number(c.variant, row).map_or(0, |v| v as u64),
                units: output.number(c.units, row),
                spent: output.number(c.spent, row),
                exact: output.number(c.exact, row).is_some_and(|v| v != 0),
                source,
                unread: why,
                latest,
                ended,
                ended_at,
            };
            read.push(((since, line, ordinal), run));
        }
        for (key, run) in read {
            if self.runs.get(&key) != Some(&run) {
                self.runs.insert(key, run);
            }
        }
        for (line, earliest) in seen {
            if self.seen.get(&line) != Some(&earliest) {
                self.seen.insert(line, earliest);
            }
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lexical, archetypes, lines) = (at.input(LEXICAL), at.input(ARCHETYPES), at.input(LINES));
        let mut sums: BTreeMap<(u32, u64, u64, Source), Sum> = BTreeMap::new();
        let mut current: BTreeMap<u64, (i32, Source)> = BTreeMap::new();
        let mut unplaced: BTreeSet<u64> = BTreeSet::new();
        for (&(since, line, _), run) in self.runs.iter() {
            let Some(slot) = self.designs.slot(at, run.country).ok().filter(|&slot| holders.country(slot).is_some()) else {
                unplaced.insert(line);
                continue;
            };
            let sum = sums.entry((slot, run.target, line, run.source)).or_insert_with(|| Sum { units: Some(0), spent: Some(0), exact: true, since, ..Sum::default() });
            sum.units = sum.units.zip(run.units).map(|(total, units)| total + i128::from(units));
            sum.spent = sum.spent.zip(run.spent).map(|(total, spent)| total + i128::from(spent));
            sum.exact &= run.exact;
            sum.since = sum.since.min(since);
            sum.ended = run.ended;
            sum.ended_at = run.ended_at;
            sum.unread = sum.unread.take().or_else(|| run.unread.clone());
            let now = current.entry(line).or_insert((run.latest, run.source));
            if run.latest > now.0 {
                *now = (run.latest, run.source);
            }
        }
        let mut rows: Vec<((u32, u64, u64, u8, u64), RowKey, Vec<Cell>, NameKey)> = Vec::new();
        self.used = Used::default();
        for ((slot, target, line, source), sum) in sums {
            let Some(country) = holders.country(slot) else { continue };
            let archetype = archetypes.find(u128::from(target)).and_then(|row| archetypes.number(self.cols.archetype, row)).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
            self.used.lines.insert(line);
            self.used.designs.insert(target);
            self.used.types.insert(archetype);
            if let Source::Design(design) = source {
                self.used.designs.insert(design);
            }
            let (_, to) = self.designs.design_keyed(at, holders, target);
            let design = match source {
                Source::Design(design) => Some(self.designs.design_keyed(at, holders, design).1),
                Source::NoStock | Source::Unread => None,
            };
            let name_key = NameKey::List(vec![to, from_key(source, design, sum.unread.as_deref()), type_key(&lexical, self.cols.literal, archetype)]);
            let seen = self.seen.get(&line).copied().unwrap_or(Seen { since: sum.since, whole: false });
            let bound = if seen.whole {
                let end = if sum.ended { sum.ended_at.unwrap_or(i32::MAX) } else { i32::MAX };
                self.uncounted.within(seen.since, end)
            } else {
                Some(counted_since(seen.since))
            };
            let partial = |value: Value| match (value, &bound) {
                (Value::Known(fixed), Some(why)) => Value::partial(fixed.get(), reason(why), Bound::AtLeast),
                (value, _) => value,
            };
            let spent = sum.spent.map_or_else(|| Value::NotRecorded(reason(NO_SPENDING)), |raw| partial(ic(raw)));
            let units = match sum.units {
                Some(units) if sum.exact => Fixed::new(units, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), |units| partial(Value::known(units))),
                _ => Value::NotRecorded(label(INEXACT)),
            };
            let factories = if sum.ended {
                Value::NotApplicable(reason(ENDED))
            } else if current.get(&line).is_some_and(|&(_, now)| now != source) {
                Value::NotApplicable(reason(EARLIER))
            } else {
                match lines.find(u128::from(line)).and_then(|row| lines.number(self.cols.active, row)) {
                    Some(active) => Value::known(Fixed::from(active)),
                    None if lines.complete() => Value::NotApplicable(reason(ENDED)),
                    None => Value::NotRecorded(reason(&lines.refusal())),
                }
            };
            let key = format!("{}/t{archetype}/v{target}/l{line}/{}", country.key.as_str(), source.key());
            let mut cells = vec![country.cells[3].clone()];
            let (names, definitions) = (&self.names, &self.definitions);
            cells.extend(self.named.entry(name_key.clone()).or_insert_with(|| name_cells(names, definitions, &name_key).unwrap_or_else(unnamed_cells)).iter().cloned());
            cells.extend([Cell::Value(spent), Cell::Value(units), Cell::Value(factories)]);
            let (code, design) = source.id();
            rows.push(((slot, target, line, code, design), RowKey::new(key), cells, name_key));
        }
        self.shown.clear();
        let kept: BTreeSet<String> = rows.iter().map(|(_, row, ..)| row.as_str().to_owned()).collect();
        self.keyed.retain(|row| kept.contains(row));
        for (id, row, cells, name_key) in rows {
            if !self.keyed.matches(&row, &name_key) {
                self.keyed.set(&row, name_key);
            }
            self.shown.set(id, row, cells);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let mut why: Vec<String> = Vec::new();
        if unplaced > 0 {
            why.push(UNPLACED.to_owned());
        }
        why.extend(self.stale.clone());
        let refused = (!why.is_empty()).then(|| reason(&why.join("; ")));
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.designs.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

fn counted_since(hour: i32) -> String {
    match game_model::calendar::game_date(hour) {
        Some(_) => format!("Counted since {}; earlier conversions were not recorded", widget_data::date::format_day(hour)),
        None => format!("Counted since hour {hour}; earlier conversions were not recorded"),
    }
}

impl Fold for Conversions {
    fn hour(&mut self, at: &Hour<'_>) {
        let _ = self.start.read(&at.input(CAMPAIGN));
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        let moved = [OUTPUT, SOURCES].iter().any(|&input| stirred(&at.input(input)));
        if moved || at.fresh {
            self.read(at);
        }
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        let links = at.input(LINKS);
        if !links.complete() {
            let why = links.refusal();
            return self.refuse(&why);
        }
        let others = stirred(&links)
            || moved_among(&at.input(LINES), |key| self.used.lines.contains(&(key as u64)))
            || moved_among(&at.input(LEXICAL), |key| self.used.types.contains(&(key as u32)))
            || moved_among(&at.input(ARCHETYPES), |key| self.used.designs.contains(&(key as u64)))
            || changed.variants.iter().any(|variant| self.used.designs.contains(variant));
        if !(self.refused || at.fresh || held || moved || others || changed.all) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(at);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_kept();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_kept();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.settle_kept();
        self.shown.settle()
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: Seam) {
        self.uncounted.restarted(seam, false);
        self.refused = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.start.export(START, out);
        self.shown.export(handover::SHOWN, out)
            && self.runs.export(RUNS, out, put_run)
            && self.seen.export(LINES_SEEN, out, put_seen)
            && self.uncounted.export(UNCOUNTED, out)
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::KEYS, RUNS, SCALARS, LINES_SEEN, UNCOUNTED, UNCOUNTED + 1, START])?;
        let bytes = handover::scalars(records, SCALARS, "the conversions' loose fields are not one record")?;
        let (stale, refused) = handover::read("conversions' fields", bytes, |r| Ok((r.opt(|r| Ok(r.str()?.to_string()))?, r.bool()?)))?;
        self.stale = stale;
        self.refused = refused;
        self.told.import();
        self.start.import(START, records)?;
        self.shown.import(handover::SHOWN, records)?;
        self.runs.import(RUNS, records, run_of)?;
        self.seen.import(LINES_SEEN, records, seen_of)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let start = self.start.changed(START, out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let runs = self.runs.changed(RUNS, out, put_run);
        let seen = self.seen.changed(LINES_SEEN, out, put_seen);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        own && start && shown && runs && seen && uncounted && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
