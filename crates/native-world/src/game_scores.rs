use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::{CountryGameScoreRow, TableId};
use widget_data::model::{Cell, Column};
use widget_data::{Fixed, Format, Value};

const fn part(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).unit("Points").decimals(5)
}

pub const PARTS: [ColumnSpec; 6] = [
    part("total", "Total Score", "The country's total game score in points: army, navy and air scores times the total multiplier; the recording holds hundred-thousandths of a point"),
    part("army", "Army", "The army score in points: the game's army count times the army multiplier"),
    part("navy", "Navy", "The navy score in points: the game's navy count times the navy multiplier"),
    part("air", "Air", "The air score in points: planes counted over the air bases the country can use, weighted by each wing's missions, times the air multiplier"),
    part("industry", "Industry", "The industry score in points: factories counted as the game counts them, times the industry multiplier"),
    part("land", "Land", "The land score in points: the game's land count times the land multiplier"),
];

pub static GAME_SCORES: Descriptor = Descriptor {
    name: "world.game-scores",
    version: 1,
    title: "Game scores by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a country the recording scores at the hour; a score whose id no slot holds is not shown and is counted as not placed",
    columns: &[NAME, PAINT, ART, TAG, PARTS[0], PARTS[1], PARTS[2], PARTS[3], PARTS[4], PARTS[5]],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A score the recording does not hold is not recorded with the recording's reason; a country without a score row has no row; the hour is refused, naming why, while CountryGameScores is not complete or who holds each tag is not known",
};

const FIELDS: [&str; 12] = ["total", "army", "navy", "air", "industry", "land", "total_reason", "army_reason", "navy_reason", "air_reason", "industry_reason", "land_reason"];

pub static DATASET: Dataset = Dataset {
    descriptor: &GAME_SCORES,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryGameScores, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(GameScores::new(), facts, DATASET.inputs),
};

const UNPLACED_WHY: &str = "Some scores could not be placed on a country because who holds a tag is not known at this hour";
const UNSCALED: &str = "The recorded score does not fit a number the table can show";

pub type Part = Result<i64, u8>;

pub fn reading(value: Option<i64>, code: Option<i64>) -> Part {
    value.ok_or_else(|| code.and_then(|c| u8::try_from(c).ok()).unwrap_or(u8::MAX))
}

pub fn cell(column: &ColumnSpec, part: Part) -> Cell {
    Cell::Value(match part {
        Ok(value) => Fixed::new(i128::from(value), column.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        Err(code) => {
            let score = column.key;
            let why = CountryGameScoreRow::REASONS.get(usize::from(code)).filter(|why| !why.is_empty());
            Value::NotRecorded(reason(&match why {
                Some(why) => format!("The {score} score was not recorded: {why}"),
                None => format!("The {score} score was not recorded at this hour"),
            }))
        }
    })
}

pub struct GameScores {
    shown: Shown<u32>,
    readings: HashMap<u32, [Part; 6]>,
    fields: [usize; 12],
    refused: bool,
    seen: u64,
}

impl Default for GameScores {
    fn default() -> Self {
        Self::new()
    }
}

impl GameScores {
    pub fn new() -> Self {
        let columns = GAME_SCORES.columns.iter().map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self { shown: Shown::new(columns.collect()), readings: HashMap::new(), fields: FIELDS.map(|f| fold::column(TableId::CountryGameScores, f)), refused: false, seen: u64::MAX }
    }

    fn read(&self, table: &In<'_>, slot: u32) -> [Part; 6] {
        std::array::from_fn(|at| reading(table.number(self.fields[at], slot), table.number(self.fields[at + 6], slot)))
    }

    fn population(&self, holding: &Holding) -> Population {
        let mut placed: BTreeSet<u32> = BTreeSet::new();
        for &id in self.readings.keys() {
            for slot in holding.slots_of_id(id).filter(|&slot| holding.held(slot)) {
                placed.extend(holding.ids_of_slot(slot).find(|id| self.readings.contains_key(id)));
            }
        }
        let unplaced = u32::try_from(self.readings.len() - placed.len()).unwrap_or(u32::MAX);
        Population { refused: holding.unresolved().map(|_| reason(UNPLACED_WHY)), unplaced, breakdown: None }
    }

    fn row(&mut self, slot: u32, held: &Holders) {
        let parts = held.holding().ids_of_slot(slot).find_map(|id| self.readings.get(&id));
        let (Some(parts), Some(country)) = (parts, held.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let mut cells: Vec<Cell> = Vec::with_capacity(GAME_SCORES.columns.len());
        cells.extend(country.cells.iter().cloned());
        cells.extend(PARTS.iter().zip(parts).map(|(column, &part)| cell(column, part)));
        self.shown.set(slot, country.key.clone(), cells);
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for GameScores {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, table) = (at.input(0), at.input(2));
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let mut recount = holding.version() != self.seen;
        self.seen = holding.version();
        if table.whole {
            self.readings = table.rows().into_iter().map(|(slot, key)| (key as u32, self.read(&table, slot))).collect();
            recount = true;
        } else {
            for &(_, key) in table.deleted() {
                recount |= self.readings.remove(&(key as u32)).is_some();
                ids.insert(key as u32);
            }
            for (slot, key) in table.touched() {
                let parts = self.read(&table, slot);
                match self.readings.insert(key as u32, parts) {
                    Some(old) if old == parts => continue,
                    Some(_) => {}
                    None => recount = true,
                }
                ids.insert(key as u32);
            }
        }
        let why = holding.refused().map(str::to_owned).or_else(|| (!table.complete()).then(|| format!("Game scores are not known at this hour: {}", table.refusal(TableId::CountryGameScores))));
        if let Some(why) = why {
            if !self.refused || table.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let all = self.refused || table.whole || table.moved || held.renamed();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            recount = true;
        }
        if recount {
            let population = self.population(holding);
            self.shown.populate(population);
        }
        let mut slots: BTreeSet<u32> = held.changed().clone();
        if all {
            slots.extend(self.shown.ids());
            slots.extend(self.readings.keys().flat_map(|&id| holding.slots_of_id(id)));
        } else {
            slots.extend(ids.iter().flat_map(|&id| holding.slots_of_id(id)));
        }
        for slot in slots {
            self.row(slot, held);
        }
    }

    fn gap(&mut self, why: &str) {
        self.readings.clear();
        self.seen = u64::MAX;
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
