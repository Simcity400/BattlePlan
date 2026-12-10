use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::categories;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{OutputPurpose, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country refitting, as world.countries shows it").label("Country");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a refit line's row; on a source design's row, the key of its refit line");
pub const TYPE: ColumnSpec = ColumnSpec::new("type", CellKind::Text, "The equipment type of the design refitted to, by its archetype, as production.spending groups it").label("Type");
pub const FROM: ColumnSpec = ColumnSpec::new("from", CellKind::Text, "On a source row, the design its ships had when read on the line; on a line's row, that design when the line had one source, else not applicable").label("Refit From");
pub const FROM_ART: ColumnSpec = ColumnSpec::new("from-art", CellKind::Art, "The icon of the design refitted from, drawn from the installed game");
pub const TO: ColumnSpec = ColumnSpec::new("to", CellKind::Text, "The design refitted to, the line's own design").label("Refit To");
pub const TO_ART: ColumnSpec = ColumnSpec::new("to-art", CellKind::Art, "The icon of the design refitted to, drawn from the installed game");
pub const SPENT: ColumnSpec = ColumnSpec::new("ic", CellKind::Value, "On a line's row, IC the line spent, ProductionLineOutput.spent_raw of its Refit rows, five decimals; not applicable on a source row, as the game spends a line's IC on the line as a whole").label("IC").unit("IC").decimals(5);
pub const REFITTED: ColumnSpec = ColumnSpec::new("refitted", CellKind::Value, "On a line's row, the ships the line delivered refitted, ProductionLineOutput.units of its Refit rows; not applicable on a source row").label("Refitted").unit("Ships");
pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "The ships read on the line with the source design, on a line's row of all its sources, from NavalRefitShips and ShipModels").label("Ships").unit("Ships");
pub const DOCKYARDS: ColumnSpec = ColumnSpec::new("dockyards", CellKind::Value, "On a running line's row, the dockyards working it now (ProductionLines.active_factories); not applicable on an ended line or a source row").label("Dockyards").unit("Dockyards");

pub const COLUMNS: [ColumnSpec; 15] = [COUNTRY, PARENT, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, TYPE, FROM, FROM_ART, TO, TO_ART, SPENT, REFITTED, SHIPS, DOCKYARDS];

pub static REFIT_HISTORY: Descriptor = Descriptor {
    name: "naval.refit-history",
    version: 1,
    title: "Naval refit history",
    shape: Shape::Table,
    key: "TAG#slot/t<archetype token>/v<design refitted to>/r<line handle> for each refit line of the country since the branch began, and that key /v<design refitted from> for each design its ships had on it; the type and design parts match production.spending's keys",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryLinks is not known. Lines are kept from the branch's start, after they end. While ProductionLineOutput, NavalRefitShips or ShipModels is not complete, what they give holds its last reading and the table says why. A line no ship of which was read has its source not recorded. IC the recording does not hold is not recorded; IC counted only since an observation began after the branch's start is at least its amount, with that date. Refitted ships with an inexact history are not recorded. A line whose country has no recorded link, or no slot holds it, is counted as not placed",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const ARCHETYPES: usize = FIRST + designs::INPUTS.len();
const PROGRESS: usize = ARCHETYPES + 1;
const LINES: usize = ARCHETYPES + 2;
const OUTPUT: usize = ARCHETYPES + 3;
const ON_LINE: usize = ARCHETYPES + 4;
const MODELS: usize = ARCHETYPES + 5;

const LINE_FIELDS: [&str; 3] = ["country", "variant", "active_factories"];
const OUTPUT_FIELDS: [&str; 8] = ["country", "variant", "units", "since_hour", "exact", "spent_raw", "purpose", "ended"];

pub static DATASET: Dataset = Dataset {
    descriptor: &REFIT_HISTORY,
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
        Input { table: TableId::VariantDefinitions, columns: &["archetype_token"], keyed: true },
        Input { table: TableId::NavalRefitProgress, columns: &["progress_raw"], keyed: true },
        Input { table: TableId::ProductionLines, columns: &LINE_FIELDS, keyed: true },
        Input { table: TableId::ProductionLineOutput, columns: &OUTPUT_FIELDS, keyed: true },
        Input { table: TableId::NavalRefitShips, columns: &["line"], keyed: true },
        Input { table: TableId::ShipModels, columns: &["variant"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(RefitHistory::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some refit lines are not listed: their country has no recorded link, or no slot holds it, at this hour";
pub const NOT_SPLIT: &str = "The game spends a refit line's IC on the line as a whole, so it is shown on the line";
pub const SEVERAL: &str = "Shown on each design refitted from";
pub const NO_SHIP: &str = "No ship on this line was read";
pub const ENDED: &str = "The line has ended";
pub const NO_SPENDING: &str = "Spending was not recorded";
pub const INEXACT: &str = "Inexact output history";
const TOO_LARGE: &str = "The figure is too large to show";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    Line(u64),
    Source(u64, u64),
}

#[derive(Clone, Copy, Debug)]
struct Run {
    units: Option<i64>,
    spent: Option<i64>,
    exact: bool,
}

#[derive(Debug, Default)]
struct Line {
    country: u32,
    target: u64,
    live: bool,
    dockyards: Option<i64>,
    runs: BTreeMap<(i32, u32), Run>,
    sources: BTreeMap<u64, BTreeSet<u64>>,
}

struct Cols {
    archetype: usize,
    literal: usize,
    country: usize,
    variant: usize,
    active: usize,
    out_country: usize,
    out_variant: usize,
    units: usize,
    since: usize,
    exact: usize,
    spent: usize,
    purpose: usize,
    line: usize,
    model: usize,
}

pub struct RefitHistory {
    names: Arc<Names>,
    designs: Designs,
    shown: Shown<Id>,
    lines: BTreeMap<u64, Line>,
    cols: Cols,
    first_hour: Option<i32>,
    stale: Vec<String>,
    refused: bool,
}

fn stirred(input: &In<'_>) -> bool {
    input.whole || input.moved || !input.quiet()
}

fn key_text(key: &str) -> Cell {
    Cell::Text(Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason("The row has no key")), TextValue::Known))
}

fn counted_since(hour: i32) -> String {
    match game_model::calendar::game_date(hour) {
        Some(date) => format!("Counted since {:04}-{:02}-{:02}; earlier refits were not recorded", date.year, date.month, date.day),
        None => format!("Counted since hour {hour}; earlier refits were not recorded"),
    }
}

impl RefitHistory {
    pub fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        let c = fold::column;
        let columns = COLUMNS.iter().map(|spec| match spec.key {
            "ic" => Column::new(spec.key, spec.label).format(Format::Number(NumberFormat::new(2).unit("IC"))),
            "refitted" | "ships" | "dockyards" => Column::new(spec.key, spec.label).format(Format::Integer),
            _ => Column::new(spec.key, spec.label),
        });
        Self {
            designs: Designs::new(Arc::clone(&names), definitions, FIRST),
            names,
            shown: Shown::new(columns.collect()),
            lines: BTreeMap::new(),
            cols: Cols {
                archetype: c(TableId::VariantDefinitions, "archetype_token"),
                literal: c(TableId::LexicalTokens, "literal"),
                country: c(TableId::ProductionLines, "country"),
                variant: c(TableId::ProductionLines, "variant"),
                active: c(TableId::ProductionLines, "active_factories"),
                out_country: c(TableId::ProductionLineOutput, "country"),
                out_variant: c(TableId::ProductionLineOutput, "variant"),
                units: c(TableId::ProductionLineOutput, "units"),
                since: c(TableId::ProductionLineOutput, "since_hour"),
                exact: c(TableId::ProductionLineOutput, "exact"),
                spent: c(TableId::ProductionLineOutput, "spent_raw"),
                purpose: c(TableId::ProductionLineOutput, "purpose"),
                line: c(TableId::NavalRefitShips, "line"),
                model: c(TableId::ShipModels, "variant"),
            },
            first_hour: None,
            stale: Vec::new(),
            refused: false,
        }
    }

    fn read(&mut self, at: &Hour<'_>) {
        let (progress, lines, output, on_line, models) = (at.input(PROGRESS), at.input(LINES), at.input(OUTPUT), at.input(ON_LINE), at.input(MODELS));
        let c = &self.cols;
        self.stale.clear();
        if progress.complete() && lines.complete() {
            for line in self.lines.values_mut() {
                line.live = false;
            }
            for (_, handle) in progress.rows() {
                let handle = handle as u64;
                let Some(row) = lines.find(u128::from(handle)) else { continue };
                let line = self.lines.entry(handle).or_default();
                line.live = true;
                line.country = lines.number(c.country, row).map_or(line.country, |v| v as u32);
                line.target = lines.number(c.variant, row).map_or(line.target, |v| v as u64);
                line.dockyards = lines.number(c.active, row);
            }
        } else {
            let table = if progress.complete() { TableId::ProductionLines } else { TableId::NavalRefitProgress };
            let input = if progress.complete() { &lines } else { &progress };
            self.stale.push(format!("Which refit lines run is shown as last read: {}", input.refusal(table)));
        }
        if output.complete() {
            for (row, key) in output.rows() {
                if output.number(c.purpose, row) != Some(i64::from(OutputPurpose::Refit.raw())) {
                    continue;
                }
                let Some(since) = output.number(c.since, row).and_then(|since| i32::try_from(since).ok()) else { continue };
                let line = self.lines.entry((key >> 32) as u64).or_default();
                if line.country == 0 {
                    line.country = output.number(c.out_country, row).map_or(0, |v| v as u32);
                }
                if line.target == 0 {
                    line.target = output.number(c.out_variant, row).map_or(0, |v| v as u64);
                }
                let run = Run { units: output.number(c.units, row), spent: output.number(c.spent, row), exact: output.number(c.exact, row).is_some_and(|v| v != 0) };
                line.runs.insert((since, key as u32), run);
            }
        } else {
            self.stale.push(format!("Refit IC is shown as last read: {}", output.refusal(TableId::ProductionLineOutput)));
        }
        if on_line.complete() && models.complete() {
            for (row, ship) in on_line.rows() {
                let ship = ship as u64;
                let Some(handle) = on_line.number(c.line, row).map(|line| line as u64).filter(|&line| line != 0) else { continue };
                let Some(design) = models.find(u128::from(ship)).and_then(|model| models.number(c.model, model)).map(|v| v as u64).filter(|&v| v != 0) else { continue };
                let line = self.lines.entry(handle).or_default();
                if design != line.target {
                    line.sources.entry(design).or_default().insert(ship);
                }
            }
        } else {
            let (input, table) = if on_line.complete() { (&models, TableId::ShipModels) } else { (&on_line, TableId::NavalRefitShips) };
            self.stale.push(format!("The designs refitted from are shown as last read: {}", input.refusal(table)));
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lexical, archetypes) = (at.input(LEXICAL), at.input(ARCHETYPES));
        let first = self.first_hour.unwrap_or(at.hour);
        let mut unplaced = 0_u32;
        self.shown.clear();
        for (&handle, line) in &self.lines {
            if line.target == 0 {
                continue;
            }
            let Some(slot) = self.designs.slot(at, line.country).ok().filter(|&slot| holders.country(slot).is_some()) else {
                unplaced += 1;
                continue;
            };
            let Some(country) = holders.country(slot) else { continue };
            let tag = country.cells[3].clone();
            let archetype = archetypes.find(u128::from(line.target)).and_then(|row| archetypes.number(self.cols.archetype, row)).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
            let kind = Cell::Text(equipment_type(&self.names, &lexical, self.cols.literal, archetype));
            let to = self.designs.design(at, holders, line.target);
            let category = to.category_cells(&self.names);
            let since = line.runs.keys().map(|&(since, _)| since).min().unwrap_or(first);
            let partial = |value: Value| match value {
                Value::Known(fixed) if since > first => Value::partial(fixed.get(), reason(&counted_since(since)), Bound::AtLeast),
                value => value,
            };
            let spent = line.runs.values().try_fold(0_i128, |total, run| run.spent.map(|spent| total + i128::from(spent)));
            let spent = spent.map_or_else(|| Value::NotRecorded(reason(NO_SPENDING)), |raw| partial(Fixed::new(raw, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)));
            let refitted = match line.runs.values().try_fold(0_i128, |total, run| run.exact.then_some(run.units).flatten().map(|units| total + i128::from(units))) {
                Some(units) => Fixed::new(units, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), |units| partial(Value::known(units))),
                None => Value::NotRecorded(reason(INEXACT)),
            };
            let dockyards = match (line.live, line.dockyards) {
                (true, Some(active)) => Value::known(Fixed::from(active)),
                (true, None) => Value::NotRecorded(reason("Refit dockyards not recorded")),
                (false, _) => Value::NotApplicable(reason(ENDED)),
            };
            let ships = line.sources.values().map(BTreeSet::len).sum::<usize>();
            let (from, from_art) = match line.sources.keys().next() {
                Some(&only) if line.sources.len() == 1 => {
                    let design = self.designs.design(at, holders, only);
                    (design.name_cell(), design.art_cell())
                }
                Some(_) => (Cell::Text(TextValue::NotApplicable(reason(SEVERAL))), Cell::Empty),
                None => (Cell::Text(TextValue::NotRecorded(reason(NO_SHIP))), Cell::Empty),
            };
            let key = format!("{}/t{archetype}/v{}/r{handle}", country.key.as_str(), line.target);
            let mut cells = vec![tag.clone(), Cell::Empty];
            cells.extend(category.clone());
            cells.extend([
                kind.clone(),
                from,
                from_art,
                to.name_cell(),
                to.art_cell(),
                Cell::Value(spent),
                Cell::Value(refitted),
                Cell::Value(Value::known(Fixed::integer(ships as i128))),
                Cell::Value(dockyards),
            ]);
            self.shown.set(Id::Line(handle), RowKey::new(key.clone()), cells);
            for (&source, on) in &line.sources {
                let design = self.designs.design(at, holders, source);
                let mut cells = vec![tag.clone(), key_text(&key)];
                cells.extend(category.clone());
                cells.extend([
                    kind.clone(),
                    design.name_cell(),
                    design.art_cell(),
                    to.name_cell(),
                    to.art_cell(),
                    Cell::Value(Value::NotApplicable(reason(NOT_SPLIT))),
                    Cell::Value(Value::NotApplicable(reason(NOT_SPLIT))),
                    Cell::Value(Value::known(Fixed::integer(on.len() as i128))),
                    Cell::Value(Value::NotApplicable(reason(SEVERAL))),
                ]);
                self.shown.set(Id::Source(handle, source), RowKey::new(format!("{key}/v{source}")), cells);
            }
        }
        let mut why: Vec<String> = Vec::new();
        if unplaced > 0 {
            why.push(UNPLACED.to_owned());
        }
        why.extend(self.stale.iter().cloned());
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

fn equipment_type(names: &Names, lexical: &In<'_>, literal: usize, token: u32) -> TextValue {
    if token == 0 {
        return TextValue::NotRecorded(reason("Equipment type not recorded"));
    }
    match lexical.find(u128::from(token)).and_then(|row| lexical.text(literal, row)).filter(|text| !text.is_empty()).map(std::str::from_utf8) {
        Some(Ok(spelling)) => names.text(spelling),
        Some(Err(_)) => TextValue::NotRecorded(reason("The equipment type token is not UTF-8")),
        None if !lexical.complete() => TextValue::NotRecorded(reason(&lexical.refusal(TableId::LexicalTokens))),
        None => TextValue::NotRecorded(reason(&format!("Lexical tokens lack equipment type token {token}"))),
    }
}

impl Fold for RefitHistory {
    fn hour(&mut self, at: &Hour<'_>) {
        self.first_hour.get_or_insert(at.hour);
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        let moved = [PROGRESS, LINES, OUTPUT, ON_LINE, MODELS].iter().any(|&input| stirred(&at.input(input)));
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
        let others = [LEXICAL, ARCHETYPES, LINKS].iter().any(|&input| stirred(&at.input(input)));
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
