use std::collections::{HashMap, HashSet};

use dataset::rows::reason;
use dataset::{ART, Descriptor, NAME, PAINT, State, TAG};
use views::common::{COUNTRIES, FOLLOW, TOP, contenders};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_core::model::{Cell, Column, RowKey, Table, Valid};
use widget_core::{Direction, Format, TextValue, Value};
use widget_table::{Col, TableBuilder, TableModel, Who, kind};

use crate::casualty_totals::{self, CASUALTY_TOTALS};
use crate::scoreboard::{self, COMMAND_POWER, MANPOWER, MEASURES, NUKES, PLANES, POLITICAL_POWER, PRODUCED, SCOREBOARD, SHIPS, STABILITY, STATES, WAR_SUPPORT};

pub const FACTORIES: &str = "factories";
pub const FACTORIES_BUILT: &str = "factoriesBuilt";
pub const FACTORIES_TOPBAR: &str = "factoriesTopbar";

const AVAILABLE: &str = "all.available";
const BUILT: &str = "all.built";
const TOP_BAR: &str = "all.top-bar";
const ABSENT: &str = "The recording holds no figure for this country at this hour.";
const MISSING: &str = "The scoreboard's tables hold no such column";
const NO_NAME: &str = "The recording holds no name for this country.";
const NO_COLUMNS: &str = "Choose at least one column to show on the scoreboard.";

const READS: &[Read] = &[
    Read { dataset: &SCOREBOARD, params: &[] },
    Read { dataset: &dataset::factories::FACTORIES, params: &[] },
    Read { dataset: &CASUALTY_TOTALS, params: &[] },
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
            (FACTORIES_TOPBAR, "Factories in Top Bar"),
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
const SHOW_FACTORIES_TOPBAR: OptionSpec = OptionSpec { name: "showFactoriesTopbar", label: "Factories in Top Bar", kind: OptionKind::Toggle { default: false } };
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
    SHOW_FACTORIES_TOPBAR,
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
    toggle: &'static str,
    label: &'static str,
    hint: &'static str,
}

const COLUMNS: [ColumnDef; 15] = [
    ColumnDef {
        key: FACTORIES,
        toggle: SHOW_FACTORIES.name,
        label: "Factories",
        hint: "Factories available after damage and other commitments.",
    },
    ColumnDef {
        key: MANPOWER.key,
        toggle: SHOW_MANPOWER.name,
        label: "Fielded manpower",
        hint: "Manpower in the field, attributed to each division's owner, as in the Army size widget's default.",
    },
    ColumnDef {
        key: STATES.key,
        toggle: SHOW_STATES.name,
        label: "States",
        hint: "States owned by the country.",
    },
    ColumnDef {
        key: casualty_totals::DEALT.key,
        toggle: SHOW_DEALT.name,
        label: "Casualties dealt",
        hint: "Recorded casualties dealt across land, naval and air.",
    },
    ColumnDef {
        key: casualty_totals::TAKEN.key,
        toggle: SHOW_TAKEN.name,
        label: "Casualties taken",
        hint: "Recorded casualties taken across land, naval and air with a known attacker, as in the Casualties widget's default. Losses without a recorded attacker are excluded.",
    },
    ColumnDef {
        key: PLANES.key,
        toggle: SHOW_PLANES.name,
        label: "Aircraft",
        hint: "Aircraft on the country's roster.",
    },
    ColumnDef {
        key: SHIPS.key,
        toggle: SHOW_SHIPS.name,
        label: "Ships",
        hint: "Ships on the country's roster.",
    },
    ColumnDef {
        key: FACTORIES_BUILT,
        toggle: SHOW_FACTORIES_BUILT.name,
        label: "Factories built",
        hint: "Factories built across military, naval and civilian groups, damaged ones included.",
    },
    ColumnDef {
        key: FACTORIES_TOPBAR,
        toggle: SHOW_FACTORIES_TOPBAR.name,
        label: "Factories in top bar",
        hint: "Factories counted in the game's top bar: built less damaged and given away.",
    },
    ColumnDef {
        key: PRODUCED.key,
        toggle: SHOW_PRODUCED.name,
        label: "Equipment produced",
        hint: "Equipment units produced since the recording began, refits excluded.",
    },
    ColumnDef {
        key: POLITICAL_POWER.key,
        toggle: SHOW_POLITICAL_POWER.name,
        label: "Political power",
        hint: "The country's political power.",
    },
    ColumnDef {
        key: COMMAND_POWER.key,
        toggle: SHOW_COMMAND_POWER.name,
        label: "Command power",
        hint: "The country's command power.",
    },
    ColumnDef {
        key: STABILITY.key,
        toggle: SHOW_STABILITY.name,
        label: "Stability",
        hint: "The country's stability.",
    },
    ColumnDef {
        key: WAR_SUPPORT.key,
        toggle: SHOW_WAR_SUPPORT.name,
        label: "War support",
        hint: "The country's war support.",
    },
    ColumnDef {
        key: NUKES.key,
        toggle: SHOW_NUKES.name,
        label: "Nukes",
        hint: "Nuclear weapons the country holds.",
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
    let factories = Joined::of(beside, &dataset::factories::FACTORIES, &[AVAILABLE, BUILT, TOP_BAR]);
    let casualties = Joined::of(beside, &CASUALTY_TOTALS, &[casualty_totals::DEALT.key, casualty_totals::TAKEN.key]);
    let own = |keys: &mut dyn Iterator<Item = &str>| keys.map(|key| state.table.column(key).ok_or_else(|| MISSING.to_owned())).collect::<Result<Vec<usize>, String>>();
    let identity = own(&mut [NAME, PAINT, ART, TAG].iter().map(|c| c.key))?;
    let measures = own(&mut MEASURES.iter().map(|c| c.key))?;
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.push(Column::new(FACTORIES, "Factories").format(Format::Integer));
    columns.push(Column::new(FACTORIES_BUILT, "Factories built").format(Format::Integer));
    columns.push(Column::new(FACTORIES_TOPBAR, "Factories in top bar").format(Format::Integer));
    columns.extend(MEASURES.iter().map(|c| Column::new(c.key, c.label).format(scoreboard::format(c))));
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

fn withheld(population: &Population) -> Option<String> {
    match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, 1) => Some("The ranking is incomplete: 1 contender is not placed.".to_owned()),
        (None, n) => Some(format!("The ranking is incomplete: {n} contenders are not placed.")),
    }
}

fn row_who(t: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>) -> Who {
    let text = match name.map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => text.clone(),
        _ => TextValue::NotRecorded(reason(NO_NAME)),
    };
    let mut who = Who::new(text);
    if let Some(Cell::Paint(p)) = paint.map(|c| t.cell(row, c)) {
        who = who.paint(*p);
    }
    if let Some(Cell::Art(a)) = art.map(|c| t.cell(row, c)) {
        who = who.art(a.clone());
    }
    who
}

pub fn board(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let joined = join(state, beside)?;
    let t = &joined.table;
    let shown: Vec<&ColumnDef> = COLUMNS.iter().filter(|def| options.toggle(def.toggle)).collect();
    if shown.is_empty() {
        return Err(NO_COLUMNS.to_owned());
    }
    let rank_key = match options.choice(RANK_BY.name) {
        "" => FACTORIES,
        chosen => chosen,
    };
    let absent = reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    let first = b.who("country", "Country").pinned().id();
    let mut built: Vec<(usize, &'static str, Col<kind::Figure>)> = Vec::with_capacity(shown.len() + 1);
    for def in &shown {
        let at = t.column(def.key).ok_or_else(|| MISSING.to_owned())?;
        let spec = &t.columns()[at];
        let id = b.figure(def.key, def.label, spec.format.clone()).hint(def.hint).bars().absent(absent.clone()).id();
        built.push((at, def.key, id));
    }
    let sort_col = match built.iter().find(|(_, k, _)| *k == rank_key).map(|(_, _, id)| *id) {
        Some(id) => id,
        None => {
            let def = COLUMNS.iter().find(|def| def.key == rank_key).ok_or_else(|| MISSING.to_owned())?;
            let at = t.column(def.key).ok_or_else(|| MISSING.to_owned())?;
            let spec = &t.columns()[at];
            let id = b.figure(&format!("sort:{}", def.key), def.label, spec.format.clone()).hidden().keep().unsortable().absent(absent.clone()).id();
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
        b.follow(follow);
    }
    let found = contenders(options, t);
    let (name, paint, art) = (t.column(NAME.key), t.column(PAINT.key), t.column(ART.key));
    for &i in &found.rows {
        let key = t.rows()[i].key.as_str();
        let mut r = b.row(key).who(first, row_who(t, i, name, paint, art));
        for &(at, _, id) in &built {
            r = r.value(id, t.cell(i, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())));
        }
        r.country(key.split_once('#').map_or(key, |(tag, _)| tag));
    }
    for tag in &found.missing {
        let none = reason(&format!("The recording holds no single row for {tag} at this hour."));
        let mut r = b.row(tag).who(first, Who::new(TextValue::from_option(Some(&**tag), none.clone())));
        for &(_, _, id) in &built {
            r = r.value(id, Value::NotRecorded(none.clone()));
        }
        r.country(tag);
    }
    if found.rows.is_empty() && found.missing.is_empty() {
        b.empty("No countries at this date.", None);
    }
    b.build().map_err(|e| e.to_string())
}

pub static TABLE: View = View {
    kind: "scoreboard",
    view: "default",
    title: "Scoreboard",
    group: "Overview",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: SCOREBOARD_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(board)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::{ART, NAME, PAINT, State, TAG};
    use views::{Beside, OptionValue, Population, Program, Side};
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Direction, Fixed, Format, TextValue, Value};
    use widget_table::TableCell;

    use super::{FACTORIES_BUILT, FACTORIES_TOPBAR, TABLE};

    fn text(value: &str) -> Cell {
        Cell::Text(TextValue::from_option(Some(value), dataset::rows::reason("no name")))
    }

    fn num(value: i64) -> Cell {
        Cell::Value(Value::known(Fixed::integer(i128::from(value))))
    }

    fn sample_states() -> (State, State, State) {
        let mut board_t = Table::new(crate::scoreboard::table_columns());
        for (key, name, tag, mp, st, pl, sh) in [
            ("KAA#0", "Kandor", "KAA", 100_000, 12, 300, 10),
            ("KBB#1", "Brelen", "KBB", 250_000, 8, 120, 40),
        ] {
            let mut cells = vec![text(name), Cell::Paint(Paint::Series(1)), Cell::Empty, text(tag), num(mp), num(st), num(pl), num(sh)];
            cells.resize(4 + crate::scoreboard::MEASURES.len(), Cell::Empty);
            board_t.push(RowKey::from(key), cells).unwrap();
        }
        let mut fac_cols: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
        fac_cols.extend(["all.available", "all.built", "all.top-bar"].iter().map(|k| Column::new(*k, *k).format(Format::Integer)));
        let mut fac_t = Table::new(fac_cols);
        fac_t.push(RowKey::from("KAA#0"), vec![text("Kandor"), Cell::Paint(Paint::Series(1)), Cell::Empty, text("KAA"), num(40), num(60), num(52)]).unwrap();
        fac_t.push(RowKey::from("KBB#1"), vec![text("Brelen"), Cell::Paint(Paint::Series(2)), Cell::Empty, text("KBB"), num(30), num(80), num(70)]).unwrap();

        let mut cas_cols: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
        cas_cols.extend(["dealt", "taken"].iter().map(|k| Column::new(*k, *k).format(Format::Integer)));
        let mut cas_t = Table::new(cas_cols);
        cas_t.push(RowKey::from("KAA#0"), vec![text("Kandor"), Cell::Paint(Paint::Series(1)), Cell::Empty, text("KAA"), num(9_000), num(4_000)]).unwrap();
        cas_t.push(RowKey::from("KBB#1"), vec![text("Brelen"), Cell::Paint(Paint::Series(2)), Cell::Empty, text("KBB"), num(15_000), num(11_000)]).unwrap();
        (State::new(board_t), State::new(fac_t), State::new(cas_t))
    }

    fn figure(model: &widget_table::TableModel, row: &str, column: &str) -> Option<Value> {
        let at = model.rows().position(&RowKey::from(row))?;
        match model.rows().cell(at, model.column(column)?) {
            TableCell::Figure(figure) => Some(figure.value.clone()),
            _ => None,
        }
    }

    #[test]
    fn scoreboard_configures_columns_ranks_by_selected_measure_and_carries_column_notes() {
        let Program::Stamped(views::Stamped::Table(program)) = TABLE.program else { panic!("scoreboard is a table") };
        let (board, factories, casualties) = sample_states();
        let sides = [Side::Read(Arc::new(factories)), Side::Read(Arc::new(casualties))];
        let beside = Beside::new(TABLE.beside(), &sides);

        let custom = TABLE
            .options([
                ("showManpower".to_owned(), OptionValue::Toggle(false)),
                ("showShips".to_owned(), OptionValue::Toggle(false)),
                ("showFactoriesBuilt".to_owned(), OptionValue::Toggle(true)),
                ("showFactoriesTopbar".to_owned(), OptionValue::Toggle(true)),
                ("rankBy".to_owned(), OptionValue::Choice(Arc::from(FACTORIES_BUILT))),
            ])
            .unwrap();
        let model = program(&custom, &board, &Population::default(), &beside, 10).unwrap();
        let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
        assert_eq!(&keys[1..], ["country", "factories", "states", "dealt", "taken", "planes", FACTORIES_BUILT, FACTORIES_TOPBAR]);
        let built_col = model.column(FACTORIES_BUILT).unwrap();
        assert_eq!(model.spec().sort, Some((u16::try_from(built_col).unwrap(), Direction::Descending)));
        assert_eq!(figure(&model, "KBB#1", FACTORIES_BUILT), Some(Value::known(Fixed::integer(80))));
        assert_eq!(figure(&model, "KAA#0", FACTORIES_TOPBAR), Some(Value::known(Fixed::integer(52))));
        let dealt_col = model.column("dealt").unwrap();
        assert!(model.spec().looks[dealt_col].hint.as_deref().is_some_and(|h| h.contains("Recorded casualties dealt")));
        assert_eq!(model.spec().looks[built_col].unit.as_deref(), None);

        let rank_hidden = TABLE
            .options([
                ("showShips".to_owned(), OptionValue::Toggle(false)),
                ("rankBy".to_owned(), OptionValue::Choice(Arc::from("ships"))),
                ("top".to_owned(), OptionValue::Count(Some(1))),
            ])
            .unwrap();
        let hidden_model = program(&rank_hidden, &board, &Population::default(), &beside, 10).unwrap();
        let sort_col = hidden_model.column("sort:ships").expect("ranking by a hidden column adds a hidden sort key");
        assert!(hidden_model.spec().looks[sort_col].hidden);
        assert_eq!(hidden_model.spec().sort, Some((u16::try_from(sort_col).unwrap(), Direction::Descending)));

        let none = TABLE
            .options([
                ("showFactories".to_owned(), OptionValue::Toggle(false)),
                ("showManpower".to_owned(), OptionValue::Toggle(false)),
                ("showStates".to_owned(), OptionValue::Toggle(false)),
                ("showDealt".to_owned(), OptionValue::Toggle(false)),
                ("showTaken".to_owned(), OptionValue::Toggle(false)),
                ("showPlanes".to_owned(), OptionValue::Toggle(false)),
                ("showShips".to_owned(), OptionValue::Toggle(false)),
            ])
            .unwrap();
        assert!(program(&none, &board, &Population::default(), &beside, 10).is_err_and(|e| e.contains("at least one column")));
    }
}
