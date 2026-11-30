use dataset::State;
use dataset::catalogue::PART;
use widget_bars::{Bind, Parts};
use widget_core::model::{Cell, Valid};
use widget_core::{Direction, Reason, TextValue, Value};
use widget_table::{TableBuilder, TableModel, Who};

use crate::common::{COUNTRIES, FOLLOW, TOP, contenders, countries};
use crate::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View, register};

const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary forces count for",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("host", "Host")], default: "owner" },
};
const OPTIONS: &[OptionSpec] = &[COUNT_FOR, TOP, FOLLOW, COUNTRIES];
const READS: &[Read] = &[Read { dataset: "land.army", params: &[("count", Param::Option("countFor"))] }];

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
register!(RACE);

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
register!(MIX);

const NO_TOTALS: &str = "The dataset holds no battalion totals";
const NO_NAME: &str = "The recording holds no name for this country.";

fn withheld(population: &crate::Population) -> Option<String> {
    match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, 1) => Some("The ranking is incomplete: 1 contender is not placed.".to_owned()),
        (None, n) => Some(format!("The ranking is incomplete: {n} contenders are not placed.")),
    }
}

fn army_table(options: &Options, state: &State, population: &crate::Population, hour: i32) -> Result<Valid<TableModel>, String> {
    let t = &state.table;
    let column = |key: &str| t.column(key);
    let total = column("battalions").ok_or(NO_TOTALS)?;
    let parts: Vec<usize> = t.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(PART)).map(|(i, _)| i).collect();
    let (name, paint, art) = (column("name"), column("paint"), column("art"));
    let not_recorded = Reason::new("The recording holds no battalion count for this country at this hour.").expect("fixed reason");
    let mut b = TableBuilder::new(hour);
    let who = b.who("country", "Country").pinned().id();
    let spec = &t.columns()[total];
    let sum = b.figure(&spec.key, &spec.label, spec.format.clone()).absent(not_recorded.clone()).id();
    let split: Vec<_> = parts.iter().map(|&c| (c, b.figure(&t.columns()[c].key, &t.columns()[c].label, t.columns()[c].format.clone()).absent(not_recorded.clone()).id())).collect();
    b.sort(sum, Direction::Descending);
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
    let contenders = contenders(options, t);
    for &i in &contenders.rows {
        let key = t.rows()[i].key.as_str();
        let text = |c: Option<usize>| match c.map(|c| t.cell(i, c)) {
            Some(Cell::Text(text)) => Some(text.clone()),
            _ => None,
        };
        let mut country = Who::new(text(name).unwrap_or_else(|| TextValue::from_option(None::<&str>, Reason::new(NO_NAME).expect("fixed reason"))));
        if let Some(Cell::Paint(p)) = paint.map(|c| t.cell(i, c)) {
            country = country.paint(p.clone());
        }
        if let Some(Cell::Art(a)) = art.map(|c| t.cell(i, c)) {
            country = country.art(a.clone());
        }
        let value = |c: usize| t.cell(i, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(not_recorded.clone()));
        let mut r = b.row(key).who(who, country).value(sum, value(total));
        for &(c, col) in &split {
            r = r.value(col, value(c));
        }
        r.country(key.split_once('#').map_or(key, |(tag, _)| tag));
    }
    for tag in &contenders.missing {
        let none = Reason::new(format!("The recording holds no single row for {tag} at this hour.")).expect("a reason");
        let mut r = b.row(tag).who(who, Who::new(TextValue::from_option(Some(&**tag), none.clone()))).value(sum, Value::NotRecorded(none.clone()));
        for &(_, col) in &split {
            r = r.value(col, Value::NotRecorded(none.clone()));
        }
        r.country(tag);
    }
    b.build().map_err(|e| e.to_string())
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
register!(TABLE);
