
use dataset::fold::{self, Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, Value};

const fn multiplier(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).decimals(5)
}

pub const MULTIPLIERS: [ColumnSpec; 6] = [
    multiplier("total", "Total Multiplier", "The game's multiplier on the total score, as the recorded game ran it"),
    multiplier("army", "Army Multiplier", "The game's multiplier on the army score, as the recorded game ran it"),
    multiplier("navy", "Navy Multiplier", "The game's multiplier on the navy score, as the recorded game ran it"),
    multiplier("air", "Air Multiplier", "The game's multiplier on the air score, as the recorded game ran it"),
    multiplier("industry", "Industry Multiplier", "The game's multiplier on the industry score, as the recorded game ran it"),
    multiplier("land", "Land Multiplier", "The game's multiplier on the land score, as the recorded game ran it"),
];

pub static SCORE_MULTIPLIERS: Descriptor = Descriptor {
    name: "world.game-score-multipliers",
    version: 1,
    title: "Game score multipliers",
    shape: Shape::Table,
    key: "One row, keyed multipliers, while the recording holds the game's score multipliers at the hour",
    columns: &MULTIPLIERS,
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A multiplier the recording does not hold is not recorded; the hour is refused, naming why, while GameScoreMultipliers is not complete",
};

const FIELDS: [&str; 6] = ["total_raw", "army_raw", "navy_raw", "air_raw", "industry_raw", "land_raw"];
const ROW: &str = "multipliers";
const UNREAD: &str = "The recording holds no value for this multiplier at this hour";
const UNSCALED: &str = "This multiplier is too large to show";

pub static DATASET: Dataset = Dataset {
    descriptor: &SCORE_MULTIPLIERS,
    inputs: &[Input { table: TableId::GameScoreMultipliers, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, _| Box::new(Multipliers::new()),
};

pub fn zero(state: &State, key: &str) -> bool {
    state.missing.is_none()
        && state.table.column(key).zip(state.table.rows().first()).is_some_and(|(at, row)| row.cells.get(at).and_then(|cell| cell.value()).and_then(Value::exact).is_some_and(Fixed::is_zero))
}

pub struct Multipliers {
    shown: Shown<u32>,
    fields: [usize; 6],
    refused: bool,
}

impl Default for Multipliers {
    fn default() -> Self {
        Self::new()
    }
}

impl Multipliers {
    pub fn new() -> Self {
        let columns = MULTIPLIERS.iter().map(|c| Column::new(c.key, c.label).format(Format::Decimal1)).collect();
        Self { shown: Shown::new(columns), fields: FIELDS.map(|f| fold::column(TableId::GameScoreMultipliers, f)), refused: false }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for Multipliers {
    fn hour(&mut self, at: &Hour<'_>) {
        let table = at.input(0);
        if !table.complete() {
            if !self.refused || table.moved {
                self.refuse(&table.refused("Game score multipliers are"));
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let rows = table.rows();
        let Some(&(slot, _)) = rows.iter().find(|&&(_, key)| key == 0).or_else(|| rows.first()) else {
            self.shown.remove(0);
            return;
        };
        let cells: Vec<Cell> = self
            .fields
            .iter()
            .map(|&field| {
                Cell::Value(match table.number(field, slot) {
                    Some(raw) => Fixed::new(i128::from(raw), 5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
                    None => Value::NotRecorded(reason(UNREAD)),
                })
            })
            .collect();
        self.shown.set(0, RowKey::from(ROW), cells);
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
