use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::categories;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{ConversionSource, OutputPurpose, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, NumberFormat, TextValue, Value};

use crate::designs::equipment_type;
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

pub static CONVERSIONS: Descriptor = Descriptor {
    name: "production.conversions",
    version: 1,
    title: "Equipment conversions",
    shape: Shape::Table,
    key: "TAG#slot/t<archetype token>/v<design converted to>/l<line handle>/<source> for each design a line of the country converted from since the branch began, where <source> is v<design converted from>, none when the line had no equipment in stock to convert from, or unread when the recording does not name it; the type and design parts match production.spending's keys",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryLinks is not known. Rows are kept from the branch's start, after their line ends. While ProductionLineOutput is not complete the rows hold their last reading and the table says why. A source the recording does not name, including every source in a recording made before ProductionLineConversions, is not recorded with its reason, and its line's conversions are one row. IC the recording does not hold is not recorded; IC counted only since an observation began after the branch's start is at least its amount, with that date. Units with an inexact history are not recorded. A line whose country has no recorded link, or no slot holds it, is counted as not placed",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const ARCHETYPES: usize = FIRST + designs::INPUTS.len();
const OUTPUT: usize = ARCHETYPES + 1;
const SOURCES: usize = ARCHETYPES + 2;
const LINES: usize = ARCHETYPES + 3;

const OUTPUT_FIELDS: [&str; 8] = ["country", "variant", "units", "since_hour", "exact", "spent_raw", "purpose", "ended"];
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
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(Conversions::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some conversion lines are not listed: their country has no recorded link, or no slot holds it, at this hour";
pub const NO_SPENDING: &str = "Spending was not recorded";
pub const INEXACT: &str = "Inexact output history";
pub const ENDED: &str = "The line has ended";
pub const EARLIER: &str = "Shown on the line's current source";
pub const NO_ROW: &str = "ProductionLineConversions holds no row for this converted output";
const TOO_LARGE: &str = "The figure is too large to show";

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
}

#[derive(Clone, Debug)]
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
}

#[derive(Default)]
struct Sum {
    units: Option<i128>,
    spent: Option<i128>,
    exact: bool,
    since: i32,
    ended: bool,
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
    source: usize,
    state: usize,
    latest: usize,
    active: usize,
}

pub struct Conversions {
    names: Arc<Names>,
    designs: Designs,
    shown: Shown<(u32, u64, u64, Source)>,
    runs: BTreeMap<(i32, u64, u32), Run>,
    cols: Cols,
    first_hour: Option<i32>,
    stale: Option<String>,
    refused: bool,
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
            designs: Designs::new(Arc::clone(&names), definitions, FIRST),
            names,
            shown: Shown::new(columns.collect()),
            runs: BTreeMap::new(),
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
                source: c(TableId::ProductionLineConversions, "source"),
                state: c(TableId::ProductionLineConversions, "state"),
                latest: c(TableId::ProductionLineConversions, "latest_hour"),
                active: c(TableId::ProductionLines, "active_factories"),
            },
            first_hour: None,
            stale: None,
            refused: false,
        }
    }

    fn read(&mut self, at: &Hour<'_>) {
        let (output, sources) = (at.input(OUTPUT), at.input(SOURCES));
        if !output.complete() {
            self.stale = Some(format!("Conversions are shown as last read: {}", output.refusal(TableId::ProductionLineOutput)));
            return;
        }
        self.stale = None;
        let unread: Option<Arc<str>> = (!sources.complete()).then(|| Arc::from(sources.refusal(TableId::ProductionLineConversions)));
        let c = &self.cols;
        for (row, key) in output.rows() {
            if output.number(c.purpose, row) != Some(i64::from(OutputPurpose::Converted.raw())) {
                continue;
            }
            let (line, ordinal) = ((key >> 32) as u64, key as u32);
            let Some(since) = output.number(c.since, row).and_then(|since| i32::try_from(since).ok()) else { continue };
            let found = if unread.is_none() { sources.find(key) } else { None };
            let state = found.and_then(|slot| sources.number(c.state, slot)).and_then(|raw| u8::try_from(raw).ok()).and_then(ConversionSource::from_raw);
            let (source, why) = match (unread.as_ref(), state) {
                (Some(why), _) => (Source::Unread, Some(Arc::clone(why))),
                (None, Some(ConversionSource::Design)) => (Source::Design(found.and_then(|slot| sources.number(c.source, slot)).map_or(0, |v| v as u64)), None),
                (None, Some(ConversionSource::NoStock)) => (Source::NoStock, None),
                (None, Some(state)) => (Source::Unread, state.refusal().map(Arc::from)),
                (None, None) => (Source::Unread, Some(Arc::from(NO_ROW))),
            };
            let latest = found.and_then(|slot| sources.number(c.latest, slot)).and_then(|h| i32::try_from(h).ok()).unwrap_or(at.hour);
            self.runs.insert(
                (since, line, ordinal),
                Run {
                    country: output.number(c.country, row).map_or(0, |v| v as u32),
                    target: output.number(c.variant, row).map_or(0, |v| v as u64),
                    units: output.number(c.units, row),
                    spent: output.number(c.spent, row),
                    exact: output.number(c.exact, row).is_some_and(|v| v != 0),
                    source,
                    unread: why,
                    latest,
                    ended: output.number(c.ended, row).is_some_and(|v| v != 0),
                },
            );
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lexical, archetypes, lines) = (at.input(LEXICAL), at.input(ARCHETYPES), at.input(LINES));
        let first = self.first_hour.unwrap_or(at.hour);
        let mut sums: BTreeMap<(u32, u64, u64, Source), Sum> = BTreeMap::new();
        let mut current: BTreeMap<u64, (i32, Source)> = BTreeMap::new();
        let mut unplaced: BTreeSet<u64> = BTreeSet::new();
        for (&(since, line, _), run) in &self.runs {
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
            sum.unread = sum.unread.take().or_else(|| run.unread.clone());
            let now = current.entry(line).or_insert((run.latest, run.source));
            if run.latest > now.0 {
                *now = (run.latest, run.source);
            }
        }
        self.shown.clear();
        for ((slot, target, line, source), sum) in sums {
            let Some(country) = holders.country(slot) else { continue };
            let archetype = archetypes.find(u128::from(target)).and_then(|row| archetypes.number(self.cols.archetype, row)).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
            let to = self.designs.design(at, holders, target);
            let (from, from_art) = match source {
                Source::Design(design) => {
                    let design = self.designs.design(at, holders, design);
                    (design.name_cell(), design.art_cell())
                }
                Source::NoStock => (Cell::Text(TextValue::NotApplicable(reason(ConversionSource::NO_STOCK))), Cell::Empty),
                Source::Unread => (Cell::Text(TextValue::NotRecorded(reason(sum.unread.as_deref().unwrap_or(ConversionSource::UNREADABLE)))), Cell::Empty),
            };
            let partial = |value: Value| match value {
                Value::Known(fixed) if sum.since > first => Value::partial(fixed.get(), reason(&counted_since(sum.since)), Bound::AtLeast),
                value => value,
            };
            let spent = sum.spent.map_or_else(|| Value::NotRecorded(reason(NO_SPENDING)), |raw| partial(ic(raw)));
            let units = match sum.units {
                Some(units) if sum.exact => Fixed::new(units, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), |units| partial(Value::known(units))),
                _ => Value::NotRecorded(reason(INEXACT)),
            };
            let factories = if sum.ended {
                Value::NotApplicable(reason(ENDED))
            } else if current.get(&line).is_some_and(|&(_, now)| now != source) {
                Value::NotApplicable(reason(EARLIER))
            } else {
                match lines.find(u128::from(line)).and_then(|row| lines.number(self.cols.active, row)) {
                    Some(active) => Value::known(Fixed::from(active)),
                    None if lines.complete() => Value::NotApplicable(reason(ENDED)),
                    None => Value::NotRecorded(reason(&lines.refusal(TableId::ProductionLines))),
                }
            };
            let key = format!("{}/t{archetype}/v{target}/l{line}/{}", country.key.as_str(), source.key());
            let mut cells = vec![country.cells[3].clone()];
            cells.extend(to.category_cells(&self.names));
            cells.extend([
                Cell::Text(equipment_type(&self.names, &lexical, self.cols.literal, archetype)),
                from,
                from_art,
                to.name_cell(),
                to.art_cell(),
                Cell::Value(spent),
                Cell::Value(units),
                Cell::Value(factories),
            ]);
            self.shown.set((slot, target, line, source), RowKey::new(key), cells);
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

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.designs.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

fn counted_since(hour: i32) -> String {
    match game_model::calendar::game_date(hour) {
        Some(date) => format!("Counted since {:04}-{:02}-{:02}; earlier conversions were not recorded", date.year, date.month, date.day),
        None => format!("Counted since hour {hour}; earlier conversions were not recorded"),
    }
}

impl Fold for Conversions {
    fn hour(&mut self, at: &Hour<'_>) {
        self.first_hour.get_or_insert(at.hour);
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
            let why = links.refusal(TableId::CountryLinks);
            return self.refuse(&why);
        }
        let others = [LINES, LEXICAL, ARCHETYPES, LINKS].iter().any(|&input| stirred(&at.input(input)));
        if !(self.refused || at.fresh || held || moved || others || changed.all || !changed.variants.is_empty()) {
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
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
