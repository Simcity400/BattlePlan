use std::collections::{HashMap, HashSet};

use dataset::rows::reason;
use dataset::{ART, Descriptor, NAME, PAINT, State, TAG};
use views::common::{COUNTRIES, FOLLOW, TOP, contenders};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_data::model::{Cell, Column, RowKey, Table, Valid};
use widget_data::{Direction, Format, Value};
use widget_models::table::{Col, TableBuilder, TableModel, kind};

use crate::casualty_totals::{self, CASUALTY_TOTALS};
use crate::scoreboard::{self, COMMAND_POWER, MANPOWER, MEASURES, NUKES, PLANES, POLITICAL_POWER, PRODUCED, SCOREBOARD, SHIPS, STABILITY, STATES, WAR_SUPPORT};
use views::table::withheld;

pub const FACTORIES: &str = "factories";
pub(crate) const FACTORIES_BUILT: &str = "factoriesBuilt";

const AVAILABLE: &str = "all.available";
const BUILT: &str = "all.built";
const ABSENT: &str = "The recording holds no figure for this country at this hour.";
const MISSING: &str = "This column is not on the scoreboard";
const KEPT_NARROW: [&str; 2] = [FACTORIES, STATES.key];
pub(crate) const NO_COLUMNS: &str = "No Columns Chosen";
pub(crate) const SHOW_FIRST: &str = "Show Factories";

const READS: &[Read] = &[
    Read { dataset: &SCOREBOARD, params: &[] },
    Read { dataset: &dataset::factories::FACTORIES, params: &[] },
    Read { dataset: &CASUALTY_TOTALS, params: &[] },
    views::series::LABELS,
];

pub const RANK_BY: OptionSpec = OptionSpec {
    name: "rankBy",
    label: "Rank By",
    kind: OptionKind::Choice {
        choices: &[
            (FACTORIES, "Factories"),
            (MANPOWER.key, "Fielded Manpower"),
            (STATES.key, "States"),
            (casualty_totals::DEALT.key, "Casualties Dealt"),
            (casualty_totals::TAKEN.key, "Casualties Taken"),
            (PLANES.key, "Aircraft"),
            (SHIPS.key, "Ships"),
            (FACTORIES_BUILT, "Factories Built"),
            (PRODUCED.key, "Equipment Produced"),
            (POLITICAL_POWER.key, "Political Power"),
            (COMMAND_POWER.key, "Command Power"),
            (STABILITY.key, "Stability"),
            (WAR_SUPPORT.key, "War Support"),
            (NUKES.key, "Nukes"),
        ],
        default: FACTORIES,
    },
};

const SHOW_FACTORIES: OptionSpec = OptionSpec { name: "showFactories", label: "Factories", kind: OptionKind::Toggle { default: true } };
const SHOW_MANPOWER: OptionSpec = OptionSpec { name: "showManpower", label: "Fielded Manpower", kind: OptionKind::Toggle { default: true } };
const SHOW_STATES: OptionSpec = OptionSpec { name: "showStates", label: "States", kind: OptionKind::Toggle { default: true } };
const SHOW_DEALT: OptionSpec = OptionSpec { name: "showDealt", label: "Casualties Dealt", kind: OptionKind::Toggle { default: true } };
const SHOW_TAKEN: OptionSpec = OptionSpec { name: "showTaken", label: "Casualties Taken", kind: OptionKind::Toggle { default: true } };
const SHOW_PLANES: OptionSpec = OptionSpec { name: "showPlanes", label: "Aircraft", kind: OptionKind::Toggle { default: true } };
const SHOW_SHIPS: OptionSpec = OptionSpec { name: "showShips", label: "Ships", kind: OptionKind::Toggle { default: true } };
const SHOW_FACTORIES_BUILT: OptionSpec = OptionSpec { name: "showFactoriesBuilt", label: "Factories Built", kind: OptionKind::Toggle { default: false } };
const SHOW_PRODUCED: OptionSpec = OptionSpec { name: "showEquipmentProduced", label: "Equipment Produced", kind: OptionKind::Toggle { default: false } };
const SHOW_POLITICAL_POWER: OptionSpec = OptionSpec { name: "showPoliticalPower", label: "Political Power", kind: OptionKind::Toggle { default: false } };
const SHOW_COMMAND_POWER: OptionSpec = OptionSpec { name: "showCommandPower", label: "Command Power", kind: OptionKind::Toggle { default: false } };
const SHOW_STABILITY: OptionSpec = OptionSpec { name: "showStability", label: "Stability", kind: OptionKind::Toggle { default: false } };
const SHOW_WAR_SUPPORT: OptionSpec = OptionSpec { name: "showWarSupport", label: "War Support", kind: OptionKind::Toggle { default: false } };
const SHOW_NUKES: OptionSpec = OptionSpec { name: "showNukes", label: "Nukes", kind: OptionKind::Toggle { default: false } };

const SCOREBOARD_OPTIONS: &[OptionSpec] = &[
    RANK_BY,
    SHOW_FACTORIES,
    SHOW_MANPOWER,
    SHOW_STATES,
    SHOW_DEALT,
    SHOW_TAKEN,
    SHOW_PLANES,
    SHOW_SHIPS,
    SHOW_FACTORIES_BUILT,
    SHOW_PRODUCED,
    SHOW_POLITICAL_POWER,
    SHOW_COMMAND_POWER,
    SHOW_STABILITY,
    SHOW_WAR_SUPPORT,
    SHOW_NUKES,
    TOP,
    FOLLOW,
    COUNTRIES,
];

struct ColumnDef {
    key: &'static str,
    toggle: OptionSpec,
}

const COLUMNS: [ColumnDef; 14] = [
    ColumnDef {
        key: FACTORIES,
        toggle: SHOW_FACTORIES,
    },
    ColumnDef {
        key: MANPOWER.key,
        toggle: SHOW_MANPOWER,
    },
    ColumnDef {
        key: STATES.key,
        toggle: SHOW_STATES,
    },
    ColumnDef {
        key: casualty_totals::DEALT.key,
        toggle: SHOW_DEALT,
    },
    ColumnDef {
        key: casualty_totals::TAKEN.key,
        toggle: SHOW_TAKEN,
    },
    ColumnDef {
        key: PLANES.key,
        toggle: SHOW_PLANES,
    },
    ColumnDef {
        key: SHIPS.key,
        toggle: SHOW_SHIPS,
    },
    ColumnDef {
        key: FACTORIES_BUILT,
        toggle: SHOW_FACTORIES_BUILT,
    },
    ColumnDef {
        key: PRODUCED.key,
        toggle: SHOW_PRODUCED,
    },
    ColumnDef {
        key: POLITICAL_POWER.key,
        toggle: SHOW_POLITICAL_POWER,
    },
    ColumnDef {
        key: COMMAND_POWER.key,
        toggle: SHOW_COMMAND_POWER,
    },
    ColumnDef {
        key: STABILITY.key,
        toggle: SHOW_STABILITY,
    },
    ColumnDef {
        key: WAR_SUPPORT.key,
        toggle: SHOW_WAR_SUPPORT,
    },
    ColumnDef {
        key: NUKES.key,
        toggle: SHOW_NUKES,
    },
];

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
        let last_hour = state.table.column(casualty_totals::LAST_HOUR.key);
        let rows = state
            .table
            .rows()
            .iter()
            .enumerate()
            .filter(|&(at, _)| last_hour.is_none_or(|c| matches!(state.table.cell(at, c), Cell::Empty)))
            .map(|(at, row)| (row.key.as_str(), at))
            .collect();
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
    let factories = Joined::of(beside, &dataset::factories::FACTORIES, &[AVAILABLE, BUILT]);
    let casualties = Joined::of(beside, &CASUALTY_TOTALS, &[casualty_totals::DEALT.key, casualty_totals::TAKEN.key]);
    let own = |keys: &mut dyn Iterator<Item = &str>| keys.map(|key| state.table.column(key).ok_or_else(|| MISSING.to_owned())).collect::<Result<Vec<usize>, String>>();
    let identity = own(&mut [NAME, PAINT, ART, TAG].iter().map(|c| c.key))?;
    let measures = own(&mut MEASURES.iter().map(|c| c.key))?;
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.push(Column::new(FACTORIES, "Factories").format(Format::Integer));
    columns.push(Column::new(FACTORIES_BUILT, "Factories Built").format(Format::Integer));
    columns.extend(MEASURES.iter().map(|c| Column::new(c.key, c.label).format(scoreboard::shown(c))));
    columns.extend([casualty_totals::DEALT, casualty_totals::TAKEN].iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    let mut out = Table::new(columns);
    let mut seen: HashSet<&str> = HashSet::with_capacity(state.table.len());
    for (at, row) in state.table.rows().iter().enumerate() {
        let key = row.key.as_str();
        let mut cells: Vec<Cell> = Vec::with_capacity(9 + MEASURES.len());
        cells.extend(identity.iter().map(|&column| state.table.cell(at, column).clone()));
        cells.extend(factories.cells(key));
        cells.extend(measures.iter().map(|&column| state.table.cell(at, column).clone()));
        cells.extend(casualties.cells(key));
        out.push(row.key.clone(), cells).map_err(|_| "The scoreboard could not be put together at this hour".to_owned())?;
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
        out.push(RowKey::from(key), cells).map_err(|_| "The scoreboard could not be put together at this hour".to_owned())?;
    }
    Ok(State::new(out))
}

pub(crate) fn board(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let joined = join(state, beside).map_err(views::not_recorded)?;
    let t = &joined.table;
    let shown: Vec<&ColumnDef> = COLUMNS.iter().filter(|def| options.toggle(def.toggle.name)).collect();
    if shown.is_empty() {
        return Err(views::Blocked::Choose(views::Ask::titled(NO_COLUMNS).offering(widget_data::body::Action::Pick(widget_data::body::Pick::toggle(SHOW_FACTORIES.name, true, SHOW_FIRST)))));
    }
    let rank_key = match options.choice(RANK_BY.name) {
        "" => FACTORIES,
        chosen => chosen,
    };
    let absent = reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    let first = b.who("country", "Country").short("Flag").pinned().id();
    let mut built: Vec<(usize, &'static str, Col<kind::Figure>)> = Vec::with_capacity(shown.len() + 1);
    for def in &shown {
        let at = t.column(def.key).ok_or_else(|| MISSING.to_owned()).map_err(views::not_recorded)?;
        let spec = &t.columns()[at];
        let short = match def.key {
            key if key == MANPOWER.key => "Fielded",
            key if key == casualty_totals::DEALT.key => "Dealt",
            key if key == casualty_totals::TAKEN.key => "Taken",
            key if key == POLITICAL_POWER.key => "PP",
            key if key == COMMAND_POWER.key => "CP",
            FACTORIES_BUILT => "Built",
            _ => def.toggle.label,
        };
        let column = b.figure(def.key, def.toggle.label, spec.format.clone()).short(short).bars().absent(absent.clone());
        let added = matches!(def.toggle.kind, OptionKind::Toggle { default: false });
        let id = column.priority(if added || KEPT_NARROW.contains(&def.key) { 1 } else { 2 }).id();
        built.push((at, def.key, id));
    }
    let sort_col = match built.iter().find(|(_, k, _)| *k == rank_key).map(|(_, _, id)| *id) {
        Some(id) => id,
        None => {
            let def = COLUMNS.iter().find(|def| def.key == rank_key).ok_or_else(|| MISSING.to_owned()).map_err(views::not_recorded)?;
            let at = t.column(def.key).ok_or_else(|| MISSING.to_owned()).map_err(views::not_recorded)?;
            let spec = &t.columns()[at];
            let id = b.figure(&format!("sort:{}", def.key), def.toggle.label, spec.format.clone()).hidden().keep().unsortable().absent(absent.clone()).id();
            built.push((at, def.key, id));
            id
        }
    };
    b.sort(sort_col, Direction::Descending);
    match withheld(population) {
        Some(why) => {
            b.warn(&why);
        }
        None => {
            b.ranked();
        }
    }
    if options.countries(COUNTRIES.name).is_empty()
        && let Some(top) = options.count(TOP.name)
    {
        b.top(top);
    }
    if let Some(follow) = options.country(FOLLOW.name) {
        b.follow(match dataset::rows::holder(t, follow) {
            Ok(Some(at)) => t.rows()[at].key.as_str(),
            _ => follow,
        });
    }
    b.emphasis(options.emphasis());
    let figures: Vec<usize> = COLUMNS.iter().filter(|def| matches!(def.toggle.kind, OptionKind::Toggle { default: true })).filter_map(|def| t.column(def.key)).collect();
    let found = contenders(options, t, &figures);
    let (name, paint, art) = (t.column(NAME.key), t.column(PAINT.key), t.column(ART.key));
    for &i in &found.rows {
        let key = t.rows()[i].key.as_str();
        let mut r = b.row(key).who(first, views::table::row_who(t, i, name, paint, art, options.country_colours()));
        for &(at, _, id) in &built {
            r = r.value(id, t.cell(i, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())));
        }
        r.country(key.split_once('#').map_or(key, |(tag, _)| tag));
    }
    for tag in &found.missing {
        let none = reason(&format!("More than one country is listed for {tag} at this hour."));
        let mut r = b.row(tag).who(first, views::common::unheld_who(beside, tag, &none));
        for &(_, _, id) in &built {
            r = r.value(id, Value::NotRecorded(none.clone()));
        }
        r.country(tag);
    }
    if found.rows.is_empty() && found.missing.is_empty() {
        b.empty("No Countries");
    }
    b.build().map_err(views::not_built)
}

pub static TABLE: View = View {
    kind: "scoreboard",
    view: "default",
    title: "Scoreboard",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: SCOREBOARD_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(board)),
};
