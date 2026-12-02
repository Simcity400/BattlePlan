use std::collections::{HashMap, HashSet};

use dataset::rows::reason;
use dataset::{ART, Descriptor, NAME, PAINT, State, TAG};
use views::series::OPTIONS;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, Side, View};
use widget_core::model::{Cell, Column, RowKey, Table, Valid};
use widget_core::{Direction, Format, Value};
use widget_table::TableModel;

use crate::casualty_totals::{self, CASUALTY_TOTALS};
use crate::scoreboard::{MANPOWER, PLANES, SCOREBOARD, SHIPS, STATES};

pub const FACTORIES: &str = "factories";
const AVAILABLE: &str = "all.available";
const ABSENT: &str = "The recording holds no figure for this country at this hour.";
const MISSING: &str = "The scoreboard's tables hold no such column";

const READS: &[Read] = &[Read { dataset: &SCOREBOARD, params: &[] }, Read { dataset: &dataset::factories::FACTORIES, params: &[] }, Read { dataset: &CASUALTY_TOTALS, params: &[] }];

const LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[
        Shown::Figure(FACTORIES),
        Shown::Figure(MANPOWER.key),
        Shown::Figure(STATES.key),
        Shown::Figure(casualty_totals::DEALT.key),
        Shown::Figure(casualty_totals::TAKEN.key),
        Shown::Figure(PLANES.key),
        Shown::Figure(SHIPS.key),
    ],
    sort: Some((FACTORIES, Direction::Descending)),
    ranked: false,
    absent: ABSENT,
    missing: MISSING,
};

struct Joined<'s> {
    state: Option<&'s State>,
    why: Option<String>,
    rows: HashMap<&'s str, usize>,
    columns: Vec<Option<usize>>,
}

impl<'s> Joined<'s> {
    fn of(beside: &Beside<'s>, dataset: &'static Descriptor, keys: &[&str]) -> Self {
        let state = match beside.of(dataset) {
            Some(Side::Read(state)) => state.as_ref(),
            Some(Side::Without(why)) => return Self::without(why.to_string(), keys),
            None => return Self::without(format!("This view reads {} beside the scoreboard, and it was not read", dataset.name), keys),
        };
        if let Some(why) = &state.missing {
            return Self::without(why.to_string(), keys);
        }
        let rows = state.table.rows().iter().enumerate().map(|(at, row)| (row.key.as_str(), at)).collect();
        Joined { state: Some(state), why: None, rows, columns: keys.iter().map(|key| state.table.column(key)).collect() }
    }

    fn without(why: String, keys: &[&str]) -> Self {
        Joined { state: None, why: Some(why), rows: HashMap::new(), columns: vec![None; keys.len()] }
    }

    fn cells(&self, key: &str) -> Vec<Cell> {
        if let Some(why) = &self.why {
            return vec![Cell::Value(Value::NotRecorded(reason(why))); self.columns.len()];
        }
        let (Some(state), Some(&row)) = (self.state, self.rows.get(key)) else { return vec![Cell::Empty; self.columns.len()] };
        self.columns.iter().map(|column| column.map_or(Cell::Empty, |c| state.table.cell(row, c).clone())).collect()
    }

    fn identity(&self, key: &str) -> Option<Vec<Cell>> {
        let (state, &row) = (self.state?, self.rows.get(key)?);
        [NAME, PAINT, ART, TAG].iter().map(|c| state.table.column(c.key).map(|at| state.table.cell(row, at).clone())).collect()
    }
}

fn join(state: &State, beside: &Beside<'_>) -> Result<State, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let factories = Joined::of(beside, &dataset::factories::FACTORIES, &[AVAILABLE]);
    let casualties = Joined::of(beside, &CASUALTY_TOTALS, &[casualty_totals::DEALT.key, casualty_totals::TAKEN.key]);
    let own = |keys: [&str; 4]| keys.iter().map(|key| state.table.column(key).ok_or_else(|| MISSING.to_owned())).collect::<Result<Vec<usize>, String>>();
    let identity = own([NAME.key, PAINT.key, ART.key, TAG.key])?;
    let measures = own([MANPOWER.key, STATES.key, PLANES.key, SHIPS.key])?;
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.push(Column::new(FACTORIES, "Factories").format(Format::Integer));
    columns.extend([MANPOWER, STATES, PLANES, SHIPS].iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    columns.extend([casualty_totals::DEALT, casualty_totals::TAKEN].iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    let mut out = Table::new(columns);
    let mut seen: HashSet<&str> = HashSet::with_capacity(state.table.len());
    for (at, row) in state.table.rows().iter().enumerate() {
        let key = row.key.as_str();
        let mut cells: Vec<Cell> = Vec::with_capacity(13);
        cells.extend(identity.iter().map(|&column| state.table.cell(at, column).clone()));
        cells.extend(factories.cells(key));
        cells.extend(measures.iter().map(|&column| state.table.cell(at, column).clone()));
        cells.extend(casualties.cells(key));
        out.push(row.key.clone(), cells).map_err(|e| format!("The scoreboard could not join its tables: {e:?}"))?;
        seen.insert(key);
    }
    let mut extra: Vec<&str> = factories.rows.keys().chain(casualties.rows.keys()).copied().filter(|key| !seen.contains(key)).collect();
    extra.sort_unstable();
    extra.dedup();
    for key in extra {
        let Some(mut cells) = factories.identity(key).or_else(|| casualties.identity(key)) else { continue };
        cells.extend(factories.cells(key));
        cells.extend(std::iter::repeat_n(Cell::Empty, measures.len()));
        cells.extend(casualties.cells(key));
        out.push(RowKey::from(key), cells).map_err(|e| format!("The scoreboard could not join its tables: {e:?}"))?;
    }
    Ok(State::new(out))
}

pub fn board(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    table(&LOOK, options, &join(state, beside)?, population, hour)
}

pub static TABLE: View = View {
    kind: "scoreboard",
    view: "default",
    title: "Scoreboard",
    group: "Overview",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Table(board),
};
