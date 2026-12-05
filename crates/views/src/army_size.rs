use std::sync::Arc;

use dataset::State;
use dataset::catalogue::PART;
use widget_bars::{Bind, Parts};
use widget_core::model::Valid;
use widget_core::{Direction, Format, NumberFormat};
use widget_table::TableModel;

use crate::common::{COUNTRIES, FOLLOW, TOP, countries};
use crate::table::{Shown, TableLook, table};
use crate::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View, When};

pub const DETAIL: &str = "army:size";

pub(crate) const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary Forces Count For",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("host", "Host")], default: "owner" },
};
pub(crate) const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: crate::MEASURE,
    kind: OptionKind::Choice {
        choices: &[("manpower", "Fielded Manpower"), ("divisions", "Divisions"), (BATTALIONS, "Battalions"), ("strength", "Strength")],
        default: "manpower",
    },
};
const BATTALIONS: &str = "battalions";
const BY_TYPE: OptionSpec = OptionSpec { name: "byType", label: "Battalions By Unit Group", kind: OptionKind::Toggle { default: false }.shown_when(When::equal(MEASURE.name, BATTALIONS)) };
const OPTIONS: &[OptionSpec] = &[COUNT_FOR, TOP, FOLLOW, COUNTRIES];
const RACE_OPTIONS: &[OptionSpec] = &[MEASURE, COUNT_FOR, BY_TYPE, TOP, FOLLOW, COUNTRIES];
const READS: &[Read] = &[Read { dataset: &dataset::catalogue::ARMY, params: &[("count", Param::Option("countFor"))] }];

pub(crate) fn unit_of(measure: &str) -> &'static str {
    match measure {
        "manpower" => "Manpower",
        "divisions" => "Divisions",
        "strength" => "Strength",
        _ => "Battalions",
    }
}

fn race(o: &Options) -> Bind {
    let measure = o.choice(MEASURE.name);
    let unit = unit_of(measure);
    let (column, label, format) = match measure {
        "manpower" => ("manpower", "Fielded Manpower", Format::Integer),
        "divisions" => ("divisions", "Divisions", Format::Integer),
        "strength" => ("strength", "Strength", Format::Number(NumberFormat::new(2))),
        _ => (BATTALIONS, "Battalions", Format::Integer),
    };
    let base = if o.toggle(BY_TYPE.name) {
        Bind::race_with_parts(column, Parts::Prefix(Arc::from(PART)))
    } else {
        Bind::race(column)
    };
    Bind { ranks: true, label: Some(Arc::from(label)), unit: Some(Arc::from(unit)), format: Some(format), detail: Some(Arc::from(DETAIL)), ..countries(base, o) }
}

pub static RACE: View = View {
    kind: "army-size",
    view: "race",
    title: "Army size",
    group: "Army",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: RACE_OPTIONS,
    choose: None,
    program: Program::Bars(race),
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
    program: Program::Bars(|o| Bind { detail: Some(Arc::from(DETAIL)), ..countries(Bind::shares("battalions", Parts::Prefix("part:".into())), o) }),
};

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Figure("battalions"), Shown::Family(PART)],
    sort: Some(("battalions", Direction::Descending)),
    ranked: true,
    absent: "The recording holds no battalion count for this country at this hour.",
    missing: "The dataset holds no battalion totals",
    empty: "No countries have armies at this date.",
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
    program: Program::Stamped(crate::Stamped::Table(army_table)),
};
