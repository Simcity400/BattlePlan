use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW};
use views::table::{Shown, TableLook, tipped};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_data::{Direction, Text, TextValue, Value};
use widget_models::table::TableModel;

use crate::agencies::{AGENCIES, NO_AGENCY_YET};
use crate::agency_upgrades_view::NOT_CREATED;

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries Shown", kind: OptionKind::Count { min: 1, max: 1_500, default: None } };
pub const RANK: OptionSpec = OptionSpec {
    name: "rank",
    label: "Top Countries By",
    kind: OptionKind::Choice { choices: &[("defense", COUNTER_INTELLIGENCE), ("active", "Active Operatives"), ("maximum", "Maximum Operatives")], default: "defense" },
};
const CI: &str = "CI";
const COUNTER_INTELLIGENCE: &str = "Counter-Intelligence";
pub const UNCREATED: OptionSpec = OptionSpec { name: "uncreated", label: "Include Agencies Not Created", kind: OptionKind::Toggle { default: false } };
const OPTIONS: &[OptionSpec] = &[TOP, RANK, UNCREATED, FOLLOW, COUNTRIES];
const OPERATIVES: Shown = Shown::OutOf { value: "active", of: "maximum", label: Some("Operatives"), tips: &[] };
const READS: &[Read] = &[Read { dataset: &AGENCIES, params: &[] }, views::series::LABELS];

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[
        Shown::Sorted { shown: &Shown::Text("defense"), by: "defense-level" },
        OPERATIVES,
        Shown::Text("agency"),
        Shown::Figure("upgrades"),
    ],
    sort: Some(("defense", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no agency reading for this country at this hour.",
    missing: "The dataset holds no intelligence agency readings",
    empty: "No Intelligence Agencies",
    hints: &[("defense", COUNTER_INTELLIGENCE)],
    noun: None,
    words: &[],
    why: None,
};

const BY_ACTIVE: TableLook = TableLook { sort: Some(("active", Direction::Descending)), ..TABLE_LOOK  };
const BY_MAXIMUM: TableLook = TableLook {
    shown: &[
        Shown::Sorted { shown: &Shown::Text("defense"), by: "defense-level" },
        Shown::Sorted { shown: &OPERATIVES, by: "maximum" },
        Shown::Text("agency"),
        Shown::Figure("upgrades"),
    ],
    sort: Some(("active", Direction::Descending)),
    ..TABLE_LOOK
};

fn shown_agencies(state: &State, options: &Options) -> Result<State, String> {
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| TABLE_LOOK.missing.to_owned());
    let [status, defense, agency] = [column("status")?, column("defense")?, column("agency")?];
    let figures = [column("upgrades")?, column("active")?, column("maximum")?, column("defense-level")?];
    let all = options.toggle(UNCREATED.name);
    let followed: Vec<&RowKey> = options.country(FOLLOW.name).map(|tag| dataset::rows::holders(t, tag).collect()).unwrap_or_default();
    let mut columns = t.columns().to_vec();
    columns[defense].label = std::sync::Arc::from(CI);
    let mut kept = Table::new(columns);
    for (at, row) in t.rows().iter().enumerate() {
        let created = matches!(t.cell(at, status), Cell::Empty);
        if !all && !created && !followed.contains(&&row.key) {
            continue;
        }
        let mut cells = row.cells.clone();
        if !created {
            cells[agency] = Cell::Text(TextValue::Known(Text::new(NOT_CREATED).expect("fixed word")));
            cells[defense] = Cell::Text(TextValue::NotApplicable(reason(NO_AGENCY_YET)));
            for figure in figures {
                cells[figure] = Cell::Value(Value::NotApplicable(reason(NO_AGENCY_YET)));
            }
        } else if let Some(level) = crate::agencies::displayed_level(t.cell(at, defense)) {
            cells[defense] = level;
        }
        kept.push(row.key.clone(), cells).map_err(|e| format!("{e:?}"))?;
    }
    Ok(State { table: kept, missing: state.missing.clone(), population: state.population.clone() })
}

fn agencies_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let look = match options.choice(RANK.name) {
        "active" => &BY_ACTIVE,
        "maximum" => &BY_MAXIMUM,
        _ => &TABLE_LOOK,
    };
    let shown = shown_agencies(state, options).map_err(views::not_recorded)?;
    tipped(look, &[], options, &shown, population, beside, hour)
}


pub static DEFAULT: View = View {
    kind: "agency-comparison",
    view: "default",
    title: "Agency Comparison",
    group: "Intelligence",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(agencies_table)),
};
