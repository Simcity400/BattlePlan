use dataset::State;
use dataset::catalogue::PART;
use widget_bars::{Bind, Parts};
use widget_core::Direction;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::common::{COUNTRIES, FOLLOW, TOP, countries};
use crate::table::{Shown, TableLook, table};
use crate::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View};

const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary forces count for",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("host", "Host")], default: "owner" },
};
const OPTIONS: &[OptionSpec] = &[COUNT_FOR, TOP, FOLLOW, COUNTRIES];
const READS: &[Read] = &[Read { dataset: &dataset::catalogue::ARMY, params: &[("count", Param::Option("countFor"))] }];

pub static RACE: View = View {
    kind: "army-size",
    view: "race",
    title: "Army size",
    group: "Army",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..countries(Bind::race("battalions"), o) }),
};

pub static MIX: View = View {
    kind: "army-size",
    view: "mix",
    title: "Army size",
    group: "Army",
    label: "Battalion mix",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| countries(Bind::shares("battalions", Parts::Prefix("part:".into())), o)),
};

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Figure("battalions"), Shown::Family(PART)],
    sort: Some(("battalions", Direction::Descending)),
    ranked: true,
    absent: "The recording holds no battalion count for this country at this hour.",
    missing: "The dataset holds no battalion totals",
};

fn army_table(options: &Options, state: &State, population: &crate::Population, _: &crate::Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    table(&TABLE_LOOK, options, state, population, hour)
}

pub static TABLE: View = View {
    kind: "army-size",
    view: "table",
    title: "Army size",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Table(army_table),
};
