use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::campaign::Start;
use dataset::categories;
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seam, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, label, reason};
use dataset::uncounted::Uncounted;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{OutputPurpose, TableId};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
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
    version: 8,
    title: "Naval refit history",
    shape: Shape::Table,
    key: "TAG#slot/t<archetype token>/v<design refitted to>/r<line handle> for each refit line of the country since the branch began, and that key /v<design refitted from> for each design its ships had on it; the type and design parts match production.spending's keys",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryLinks is not known. Lines are kept from the branch's start, after they end. While ProductionLineOutput, NavalRefitShips or ShipModels is not complete, what they give holds its last reading and the table says why. A line no ship of which was read has its source not recorded. IC the recording does not hold is not recorded; IC counted only since an observation began after the branch's start is at least its amount, with that date, unless it began by the campaign's first hour (Campaign.start, or NGame.START_DATE in a recording made before that was recorded or whose start the collector refused). Refitted ships with an inexact history are not recorded. A line running through hours the fold could not count (hours no session read, or the hour of a load whose run was not handed its parent's reading of it) counts its IC and refits as at least what was recorded, naming those hours. A line whose country has no recorded link, or no slot holds it, is counted as not placed",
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
const CAMPAIGN: usize = ARCHETYPES + 6;

const LINE_FIELDS: [&str; 3] = ["country", "variant", "active_factories"];
const OUTPUT_FIELDS: [&str; 9] = ["country", "variant", "units", "since_hour", "exact", "spent_raw", "purpose", "ended", "observed_since_creation"];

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
        dataset::campaign::INPUT,
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(RefitHistory::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some refit lines are not listed because their country is not known at this hour";
pub const NOT_SPLIT: &str = "The game spends a refit line's IC on the line as a whole, so it is shown on the line";
pub const SEVERAL: &str = "Shown on each design refitted from";
pub const NO_SHIP: &str = "No ship on this line was read";
pub const ENDED: &str = "The line has ended";
pub const NO_SPENDING: &str = "Spending was not recorded";
pub const INEXACT: &str = "Inexact output history";
const TOO_LARGE: &str = "The figure is too large to show";
const TYPE_MISSING: &str = "Equipment type not recorded";
const TYPE_UNREAD: &str = "This equipment type's name could not be read from the recording";
const TYPE_UNNAMED: &str = "This equipment type's name was not recorded";
const UNNAMED: &str = "This recording does not hold the name of this refit's design or type";

const LINES_KEPT: u8 = handover::OWN;
const SCALARS: u8 = handover::OWN + 1;
const UNCOUNTED: u8 = handover::OWN + 2;
const START: u8 = UNCOUNTED + Uncounted::PARTS;

const FROM_SEVERAL: u8 = 0;
const FROM_NO_SHIP: u8 = 1;
const TYPE_SPELT: u8 = 0;
const TYPE_REFUSED: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    units: Option<i64>,
    spent: Option<i64>,
    exact: bool,
    whole: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Line {
    country: u32,
    target: u64,
    live: bool,
    ended_at: Option<i32>,
    dockyards: Option<i64>,
    runs: BTreeMap<(i32, u32), Run>,
    sources: BTreeMap<u64, BTreeSet<u64>>,
}

fn put_line(line: &Line, w: &mut Writer) {
    w.u64(u64::from(line.country));
    w.u64(line.target);
    w.bool(line.live);
    w.opt(&line.ended_at, |w, hour| w.i64(i64::from(*hour)));
    w.opt(&line.dockyards, |w, v| w.i64(*v));
    let runs: Vec<(&(i32, u32), &Run)> = line.runs.iter().collect();
    w.list(&runs, |w, ((since, ordinal), run)| {
        w.i64(i64::from(*since));
        w.u64(u64::from(*ordinal));
        w.opt(&run.units, |w, v| w.i64(*v));
        w.opt(&run.spent, |w, v| w.i64(*v));
        w.bool(run.exact);
        w.bool(run.whole);
    });
    let sources: Vec<(&u64, &BTreeSet<u64>)> = line.sources.iter().collect();
    w.list(&sources, |w, (design, ships)| {
        w.u64(**design);
        let ships: Vec<u64> = ships.iter().copied().collect();
        w.list(&ships, |w, ship| w.u64(*ship));
    });
}

fn line_of(r: &mut Reader<'_>) -> Result<Line, CodecError> {
    let narrow = |v: u64| u32::try_from(v).map_err(|_| CodecError::BadNumber);
    let country = narrow(r.u64()?)?;
    let (target, live) = (r.u64()?, r.bool()?);
    let ended_at = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
    let dockyards = r.opt(|r| r.i64())?;
    let runs = r.list(|r| {
        let since = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        let ordinal = narrow(r.u64()?)?;
        Ok(((since, ordinal), Run { units: r.opt(|r| r.i64())?, spent: r.opt(|r| r.i64())?, exact: r.bool()?, whole: r.bool()? }))
    })?;
    let sources = r.list(|r| Ok((r.u64()?, r.list(|r| r.u64())?.into_iter().collect::<BTreeSet<u64>>())))?;
    Ok(Line { country, target, live, ended_at, dockyards, runs: runs.into_iter().collect(), sources: sources.into_iter().collect() })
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
    observed: usize,
    line: usize,
    model: usize,
}

pub struct RefitHistory {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    shown: Shown<(u64, u64)>,
    lines: Kept<u64, Line>,
    keyed: Keyed,
    uncounted: Uncounted,
    named: HashMap<NameKey, Vec<Cell>>,
    cols: Cols,
    start: Start,
    stale: Vec<String>,
    refused: bool,
    told: Scalars,
}

fn stirred(input: &In<'_>) -> bool {
    input.whole || input.moved || !input.quiet()
}

fn key_text(key: &str) -> Cell {
    Cell::Text(Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason("The row has no key")), TextValue::Known))
}

fn counted_since(hour: i32) -> String {
    match game_model::calendar::game_date(hour) {
        Some(_) => format!("Counted since {}; earlier refits were not recorded", widget_data::date::format_day(hour)),
        None => format!("Counted since hour {hour}; earlier refits were not recorded"),
    }
}

fn type_key(lexical: &In<'_>, literal: usize, token: u32) -> NameKey {
    let refused = |why: &str| NameKey::List(vec![NameKey::Code(TYPE_REFUSED), NameKey::Recorded(Arc::from(why))]);
    if token == 0 {
        return refused(TYPE_MISSING);
    }
    match lexical.find(u128::from(token)).and_then(|row| lexical.text(literal, row)).filter(|text| !text.is_empty()).map(std::str::from_utf8) {
        Some(Ok(spelling)) => NameKey::List(vec![NameKey::Code(TYPE_SPELT), NameKey::Spelling(Arc::from(spelling))]),
        Some(Err(_)) => refused(TYPE_UNREAD),
        None if !lexical.complete() => refused(&lexical.refusal()),
        None => refused(TYPE_UNNAMED),
    }
}

fn type_text(names: &Names, key: &NameKey) -> Option<TextValue> {
    match key.list() {
        [NameKey::Code(TYPE_SPELT), NameKey::Spelling(spelling)] => Some(names.text(spelling)),
        [NameKey::Code(TYPE_REFUSED), NameKey::Recorded(why)] => Some(TextValue::NotRecorded(reason(why))),
        _ => None,
    }
}

fn name_cells(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<Vec<Cell>> {
    let [to, from, kind] = key.list() else { return None };
    let to = designs::design_of_key(names, definitions, to)?;
    let (from, from_art) = match from {
        NameKey::Code(FROM_SEVERAL) => (Cell::Text(TextValue::NotApplicable(reason(SEVERAL))), Cell::Empty),
        NameKey::Code(FROM_NO_SHIP) => (Cell::Text(TextValue::NotRecorded(reason(NO_SHIP))), Cell::Empty),
        design => {
            let design = designs::design_of_key(names, definitions, design)?;
            (design.name_cell(), design.art_cell())
        }
    };
    let mut cells = Vec::with_capacity(NAMED_COLUMNS.len());
    cells.extend(to.category_cells(names));
    cells.extend([Cell::Text(type_text(names, kind)?), from, from_art, to.name_cell(), to.art_cell()]);
    Some(cells)
}

pub const NAMED_COLUMNS: [&str; 9] = ["factory", "category", "category-art", "category-key", "type", "from", "from-art", "to", "to-art"];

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

impl RefitHistory {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let c = fold::column;
        let columns = COLUMNS.iter().map(|spec| match spec.key {
            "ic" => Column::new(spec.key, spec.label).format(Format::Number(NumberFormat::new(2).unit("IC"))),
            "refitted" | "ships" | "dockyards" => Column::new(spec.key, spec.label).format(Format::Integer),
            _ => Column::new(spec.key, spec.label),
        });
        Self {
            start: Start::new(&definitions),
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            shown: Shown::new(columns.collect()),
            lines: Kept::new(),
            keyed: Keyed::default(),
            uncounted: Uncounted::new(),
            named: HashMap::new(),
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
                observed: c(TableId::ProductionLineOutput, "observed_since_creation"),
                line: c(TableId::NavalRefitShips, "line"),
                model: c(TableId::ShipModels, "variant"),
            },
            stale: Vec::new(),
            refused: false,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.list(&self.stale, |w, why| w.str(why));
            w.bool(self.refused);
        })
    }

    fn settle_kept(&mut self) {
        self.lines.settle();
        self.uncounted.settle();
        self.keyed.settle();
    }

    fn put(&mut self, handle: u64, next: Line) {
        if self.lines.get(&handle) != Some(&next) {
            self.lines.insert(handle, next);
        }
    }

    fn read(&mut self, at: &Hour<'_>) {
        let (progress, lines, output, on_line, models) = (at.input(PROGRESS), at.input(LINES), at.input(OUTPUT), at.input(ON_LINE), at.input(MODELS));
        let c = &self.cols;
        self.stale.clear();
        let mut stale = Vec::new();
        let mut updates: Vec<(u64, Line)> = Vec::new();
        if progress.complete() && lines.complete() {
            let mut live: BTreeMap<u64, (Option<u32>, Option<u64>, Option<i64>)> = BTreeMap::new();
            for (_, handle) in progress.rows() {
                let handle = handle as u64;
                let Some(row) = lines.find(u128::from(handle)) else { continue };
                live.insert(handle, (lines.number(c.country, row).map(|v| v as u32), lines.number(c.variant, row).map(|v| v as u64), lines.number(c.active, row)));
            }
            for (&handle, line) in self.lines.iter() {
                if line.live && !live.contains_key(&handle) {
                    updates.push((handle, Line { live: false, ended_at: line.ended_at.or(Some(at.hour)), ..line.clone() }));
                }
            }
            for (handle, (country, target, dockyards)) in live {
                let line = self.lines.get(&handle).cloned().unwrap_or_default();
                updates.push((handle, Line { live: true, ended_at: None, country: country.unwrap_or(line.country), target: target.unwrap_or(line.target), dockyards, ..line }));
            }
        } else {
            stale.push(String::from("Which refit lines run is shown as last read"));
        }
        for (handle, line) in updates.drain(..) {
            self.put(handle, line);
        }
        let c = &self.cols;
        if output.complete() {
            for (row, key) in output.rows() {
                if output.number(c.purpose, row) != Some(i64::from(OutputPurpose::Refit.raw())) {
                    continue;
                }
                let Some(since) = output.number(c.since, row).and_then(|since| i32::try_from(since).ok()) else { continue };
                let handle = (key >> 32) as u64;
                let mut line = updates.iter().rev().find(|(held, _)| *held == handle).map(|(_, line)| line.clone()).or_else(|| self.lines.get(&handle).cloned()).unwrap_or_default();
                if line.country == 0 {
                    line.country = output.number(c.out_country, row).map_or(0, |v| v as u32);
                }
                if line.target == 0 {
                    line.target = output.number(c.out_variant, row).map_or(0, |v| v as u64);
                }
                let whole = self.start.began_by(i64::from(since)) || output.number(c.observed, row).is_some_and(|v| v != 0);
                line.runs.insert((since, key as u32), Run { units: output.number(c.units, row), spent: output.number(c.spent, row), exact: output.number(c.exact, row).is_some_and(|v| v != 0), whole });
                updates.push((handle, line));
            }
        } else {
            stale.push(String::from("Refit IC is shown as last read"));
        }
        for (handle, line) in updates.drain(..) {
            self.put(handle, line);
        }
        let c = &self.cols;
        if on_line.complete() && models.complete() {
            let mut seen: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
            for (row, ship) in on_line.rows() {
                let ship = ship as u64;
                let Some(handle) = on_line.number(c.line, row).map(|line| line as u64).filter(|&line| line != 0) else { continue };
                let Some(design) = models.find(u128::from(ship)).and_then(|model| models.number(c.model, model)).map(|v| v as u64).filter(|&v| v != 0) else { continue };
                seen.entry(handle).or_default().push((design, ship));
            }
            for (handle, ships) in seen {
                let mut line = self.lines.get(&handle).cloned().unwrap_or_default();
                for (design, ship) in ships {
                    if design != line.target {
                        line.sources.entry(design).or_default().insert(ship);
                    }
                }
                updates.push((handle, line));
            }
        } else {
            stale.push(String::from("The designs refitted from are shown as last read"));
        }
        for (handle, line) in updates {
            self.put(handle, line);
        }
        self.stale = stale;
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lexical, archetypes) = (at.input(LEXICAL), at.input(ARCHETYPES));
        let mut unplaced = 0_u32;
        let mut rows: Vec<((u64, u64), RowKey, Vec<Cell>, NameKey)> = Vec::new();
        let held: Vec<(u64, Line)> = self.lines.iter().map(|(&handle, line)| (handle, line.clone())).collect();
        for (handle, line) in held {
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
            let kind = type_key(&lexical, self.cols.literal, archetype);
            let (_, to) = self.designs.design_keyed(at, holders, line.target);
            let bound = match line.runs.iter().next() {
                Some((&(since, _), run)) if !run.whole => Some(counted_since(since)),
                Some((&(since, _), _)) => self.uncounted.within(since, if line.live { i32::MAX } else { line.ended_at.unwrap_or(i32::MAX) }),
                None => None,
            };
            let partial = |value: Value| match (value, &bound) {
                (Value::Known(fixed), Some(why)) => Value::partial(fixed.get(), reason(why), Bound::AtLeast),
                (value, _) => value,
            };
            let spent = line.runs.values().try_fold(0_i128, |total, run| run.spent.map(|spent| total + i128::from(spent)));
            let spent = spent.map_or_else(|| Value::NotRecorded(reason(NO_SPENDING)), |raw| partial(Fixed::new(raw, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)));
            let refitted = match line.runs.values().try_fold(0_i128, |total, run| run.exact.then_some(run.units).flatten().map(|units| total + i128::from(units))) {
                Some(units) => Fixed::new(units, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), |units| partial(Value::known(units))),
                None => Value::NotRecorded(label(INEXACT)),
            };
            let dockyards = match (line.live, line.dockyards) {
                (true, Some(active)) => Value::known(Fixed::from(active)),
                (true, None) => Value::NotRecorded(reason("Refit dockyards not recorded")),
                (false, _) => Value::NotApplicable(reason(ENDED)),
            };
            let ships = line.sources.values().map(BTreeSet::len).sum::<usize>();
            let from = match line.sources.keys().next() {
                Some(&only) if line.sources.len() == 1 => self.designs.design_keyed(at, holders, only).1,
                Some(_) => NameKey::Code(FROM_SEVERAL),
                None => NameKey::Code(FROM_NO_SHIP),
            };
            let key = format!("{}/t{archetype}/v{}/r{handle}", country.key.as_str(), line.target);
            let line_key = NameKey::List(vec![to.clone(), from, kind.clone()]);
            let mut cells = vec![tag.clone(), Cell::Empty];
            cells.extend(self.named_cells(&line_key));
            cells.extend([Cell::Value(spent), Cell::Value(refitted), Cell::Value(Value::known(Fixed::integer(ships as i128))), Cell::Value(dockyards)]);
            rows.push(((handle, 0), RowKey::new(key.clone()), cells, line_key));
            for (&source, on) in &line.sources {
                let source_key = NameKey::List(vec![to.clone(), self.designs.design_keyed(at, holders, source).1, kind.clone()]);
                let mut cells = vec![tag.clone(), key_text(&key)];
                cells.extend(self.named_cells(&source_key));
                cells.extend([
                    Cell::Value(Value::NotApplicable(reason(NOT_SPLIT))),
                    Cell::Value(Value::NotApplicable(reason(NOT_SPLIT))),
                    Cell::Value(Value::known(Fixed::integer(on.len() as i128))),
                    Cell::Value(Value::NotApplicable(reason(SEVERAL))),
                ]);
                rows.push(((handle, source), RowKey::new(format!("{key}/v{source}")), cells, source_key));
            }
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
        let mut why: Vec<String> = Vec::new();
        if unplaced > 0 {
            why.push(UNPLACED.to_owned());
        }
        why.extend(self.stale.iter().cloned());
        let refused = (!why.is_empty()).then(|| reason(&why.join("; ")));
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn named_cells(&mut self, key: &NameKey) -> Vec<Cell> {
        let (names, definitions) = (&self.names, &self.definitions);
        self.named.entry(key.clone()).or_insert_with(|| name_cells(names, definitions, key).unwrap_or_else(unnamed_cells)).clone()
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

impl Fold for RefitHistory {
    fn hour(&mut self, at: &Hour<'_>) {
        let started = self.start.read(&at.input(CAMPAIGN));
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        let moved = started || [PROGRESS, LINES, OUTPUT, ON_LINE, MODELS].iter().any(|&input| stirred(&at.input(input)));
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
        self.shown.export(handover::SHOWN, out) && self.lines.export(LINES_KEPT, out, put_line) && self.uncounted.export(UNCOUNTED, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::KEYS, LINES_KEPT, SCALARS, UNCOUNTED, UNCOUNTED + 1, START])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the refit history's loose fields are not one record".to_owned());
        };
        let (stale, refused) = handover::read("refit history's fields", bytes, |r| Ok((r.list(|r| Ok(r.str()?.to_string()))?, r.bool()?)))?;
        self.stale = stale;
        self.refused = refused;
        self.told.import();
        self.start.import(START, records)?;
        self.shown.import(handover::SHOWN, records)?;
        self.lines.import(LINES_KEPT, records, line_of)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let start = self.start.changed(START, out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let lines = self.lines.changed(LINES_KEPT, out, put_line);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        own && start && shown && lines && uncounted && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
