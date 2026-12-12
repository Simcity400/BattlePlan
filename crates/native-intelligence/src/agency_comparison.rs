use dataset::State;
use views::common::{COUNTRIES, FOLLOW};
use views::table::{Shown, TableLook, tipped};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_models::table::TableModel;

use crate::agencies::AGENCIES;

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries Shown", kind: OptionKind::Count { min: 1, max: 1_500, default: None } };
pub const RANK: OptionSpec = OptionSpec {
    name: "rank",
    label: "Top Countries By",
    kind: OptionKind::Choice { choices: &[("defense", "Counter-Intelligence"), ("active", "Active Operatives"), ("maximum", "Maximum Operatives")], default: "defense" },
};
pub const UNCREATED: OptionSpec = OptionSpec { name: "uncreated", label: "Include Agencies Not Created", kind: OptionKind::Toggle { default: false } };
const OPTIONS: &[OptionSpec] = &[TOP, RANK, UNCREATED, FOLLOW, COUNTRIES];
const TIPS: &[&str] = &["status"];
const OPERATIVES: Shown = Shown::OutOf { value: "active", of: "maximum", label: Some("Operatives"), tips: &[] };
const READS: &[Read] = &[Read { dataset: &AGENCIES, params: &[] }, views::series::LABELS];

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[
        Shown::Text("agency"),
        Shown::Figure("upgrades"),
        Shown::Sorted { shown: &Shown::Text("defense"), by: "defense-level" },
        OPERATIVES,
    ],
    sort: Some(("defense", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no agency reading for this country at this hour.",
    missing: "The dataset holds no intelligence agency readings",
    empty: "No Intelligence Agencies",
    hints: &[],
    noun: None,
    words: &[],
    why: None,
};

const BY_ACTIVE: TableLook = TableLook { sort: Some(("active", Direction::Descending)), ..TABLE_LOOK  };
const BY_MAXIMUM: TableLook = TableLook {
    shown: &[
        Shown::Text("agency"),
        Shown::Figure("upgrades"),
        Shown::Sorted { shown: &Shown::Text("defense"), by: "defense-level" },
        Shown::Sorted { shown: &OPERATIVES, by: "maximum" },
    ],
    sort: Some(("active", Direction::Descending)),
    ..TABLE_LOOK
};

fn created_only(state: &State, followed: Option<&str>) -> Result<State, String> {
    let t = &state.table;
    let status = t.column("status").ok_or_else(|| TABLE_LOOK.missing.to_owned())?;
    let followed: Vec<&RowKey> = followed.map(|tag| dataset::rows::holders(t, tag).collect()).unwrap_or_default();
    let mut kept = Table::new(t.columns().to_vec());
    for (at, row) in t.rows().iter().enumerate() {
        if matches!(t.cell(at, status), Cell::Empty) || followed.contains(&&row.key) {
            kept.push(row.key.clone(), row.cells.clone()).map_err(|e| format!("{e:?}"))?;
        }
    }
    Ok(State { table: kept, missing: state.missing.clone(), population: state.population.clone() })
}

fn agencies_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let look = match options.choice(RANK.name) {
        "active" => &BY_ACTIVE,
        "maximum" => &BY_MAXIMUM,
        _ => &TABLE_LOOK,
    };
    if options.toggle(UNCREATED.name) {
        tipped(look, TIPS, options, state, population, beside, hour)
    } else {
        tipped(look, TIPS, options, &created_only(state, options.country(FOLLOW.name)).map_err(views::not_recorded)?, population, beside, hour)
    }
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
