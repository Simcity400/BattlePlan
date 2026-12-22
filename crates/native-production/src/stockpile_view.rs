use dataset::State;
use views::common::COUNTRY;
use views::series::{self, HOLDERS, LABELS, Labels, Lines, Look, Names, PartBand, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_data::model::{Cell, Table, Valid};
use widget_data::format::Percent;
use widget_data::{Direction, Format, NumberFormat, Reason, TextValue, Value};
use widget_models::table::{Kind, TableBuilder, TableModel, TipLine, Who};
use widget_models::time_chart::TimeChartModel;

use crate::organisations::filter_country_rows;
use crate::stockpile::{ABSENT, BALANCE, NEED, ORIGIN, PRODUCED, SHARE, SHARE_DECIMALS, STOCKPILE, STORED};
use crate::type_names::TYPE_NAMES;

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const TABLE_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[("rows", views::Param::Owned(COUNTRY.name))] }, LABELS];
const BY_TYPE: &str = "Kept for the whole equipment type";
const TIME_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[] }, HOLDERS, Read { dataset: &STOCKPILE, params: &[] }, Read { dataset: &TYPE_NAMES, params: &[] }];
const CHOOSE: &str = "Choose a country to see its equipment stockpile.";
const MISSING: &str = "Equipment stockpiles were not recorded";
const EMPTY: &str = "No Equipment In Stockpile";
const NO_NAME: &str = "The recording holds no name for this equipment type.";

fn design_of(key: &str) -> Option<&str> {
    key.rsplit_once("/v#").map(|(parent, _)| parent)
}

fn stockpile_table(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let filtered = filter_country_rows(state, tag)?;
    let t: &Table = &filtered.table;
    let column = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (stored, produced, need, balance) = (column(STORED.key).map_err(views::not_recorded)?, column(PRODUCED.key).map_err(views::not_recorded)?, column(NEED.key).map_err(views::not_recorded)?, column(BALANCE.key).map_err(views::not_recorded)?);
    let (name, art, origin) = (t.column(dataset::NAME.key), t.column(dataset::ART.key), t.column(ORIGIN.key));
    let labels = Labels::of(beside);
    let parents: std::collections::HashSet<&str> = t.rows().iter().filter_map(|r| design_of(r.key.as_str())).collect();
    let origin_of = |row: usize| origin.and_then(|c| t.cell(row, c).value()).and_then(Value::exact).and_then(|f| u64::try_from(f.trunc()).ok());
    let name_of = |row: usize| name.and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).map(|n| n.as_str().to_owned());
    let mut named_twice: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
    for row in 0..t.len() {
        if let (Some(parent), Some(design)) = (design_of(t.rows()[row].key.as_str()), name_of(row)) {
            *named_twice.entry((parent.to_owned(), design)).or_default() += 1;
        }
    }
    let format = |at: usize| t.columns()[at].format.clone();
    let absent = dataset::rows::reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    b.noun("Equipment Type", "Equipment Types");
    let first = b.who("item", "Equipment").pinned().id();
    let made = b.figure(PRODUCED.key, "Output Per Day", format(produced)).short("Output/Day").unit("Units").priority(3).absent(absent.clone()).id();
    let held = b.figure(STORED.key, STORED.label, format(stored)).short("Held").unit("Units").priority(1).keep().absent(absent.clone()).id();
    let needed = b.figure(NEED.key, NEED.label, format(need)).unit("Units").priority(2).absent(absent.clone()).inapplicable("").id();
    let left = b.figure_as(BALANCE.key, BALANCE.label, format(balance), Kind::TwoWay).short("Net").unit("Units").priority(1).keep().absent(absent.clone()).inapplicable("").id();
    b.sort(left, Direction::Ascending);
    let read = |row: usize, at: usize| t.cell(row, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));
    for row in 0..t.len() {
        let named = match name.map(|c| t.cell(row, c)) {
            Some(Cell::Text(text)) => text.clone(),
            _ => TextValue::NotRecorded(Reason::new(NO_NAME).expect("fixed reason")),
        };
        let who = match art.map(|c| t.cell(row, c)) {
            Some(Cell::Art(a)) => Who::new(named).art(a.clone()),
            _ => Who::new(named),
        };
        let key = t.rows()[row].key.as_str();
        match design_of(key) {
            Some(parent) => {
                let by_type = || Value::NotApplicable(Reason::new(BY_TYPE).expect("fixed reason"));
                let slot = origin_of(row);
                let twice = name_of(row).is_some_and(|design| named_twice.get(&(parent.to_owned(), design)).is_some_and(|&n| n > 1));
                let id = || key.rsplit_once("/v#").map_or_else(String::new, |(_, id)| format!("#{id}"));
                let who = match (twice, slot) {
                    (true, Some(slot)) => who.sub(labels.who(slot).0),
                    (true, None) => who.sub(TextValue::from_option(Some(&id()), Reason::new(NO_NAME).expect("fixed reason"))),
                    (false, _) => who,
                };
                let tips = slot.map(|slot| {
                    let (name, _, art) = labels.who(slot);
                    TipLine { art, ..TipLine::text(ORIGIN.label, name) }
                }).into_iter().collect();
                b.row(key).who(first, who).value(held, read(row, stored)).value(made, read(row, produced)).value(needed, by_type()).value(left, by_type()).parent(parent).tips(tips);
            }
            None => {
                let r = b.row(key).who(first, who).value(held, read(row, stored)).value(made, read(row, produced)).value(needed, read(row, need)).value(left, read(row, balance));
                if parents.contains(key) {
                    r.branch();
                }
            }
        }
    }
    if t.is_empty() {
        b.empty(EMPTY);
    }
    b.build().map_err(views::not_built)
}

pub static BARS: View = View {
    kind: "equipment-stockpile",
    view: "bars",
    title: "Equipment Stockpile",
    label: "Table",
    family: Family::Table,
    reads: TABLE_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(stockpile_table)),
};

const STOCK: &str = "stock";
const SHARE_OF_NEED: &str = "share";
pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: views::MEASURE, kind: OptionKind::Measure { choices: &[(STOCK, STORED.label), (SHARE_OF_NEED, "Surplus Or Shortage, Share Of Need")], default: STOCK } };
const TIME_OPTIONS: &[OptionSpec] = &[COUNTRY, MEASURE, views::chart::END_LABELS, views::chart::LEGEND, views::chart::HIDDEN];
const STOCK_LOOK: Look = Look { measure: STORED.label, format: Format::Integer, decimals: STORED.decimals, step: true, absent: ABSENT };
const SHARE_LOOK: Look = Look { measure: "Surplus Or Shortage, Share Of Need", format: Format::Number(NumberFormat { decimals: 1, fixed: false, signed: true, percent: Percent::Points, unit: None }), decimals: SHARE_DECIMALS, step: true, absent: ABSENT };
const PARTS: Parts = Parts::lines(Names::LabelsOr(&STOCKPILE, &TYPE_NAMES));

fn measured(options: &Options, beside: &Beside<'_>) -> (&'static Look, Lines) {
    let lines = Lines::parts(options, beside, &PARTS);
    match options.choice(MEASURE.name) {
        SHARE_OF_NEED => (&SHARE_LOOK, lines.balance().banded(PartBand { mask: SHARE, value: SHARE })),
        _ => (&STOCK_LOOK, lines.banded(PartBand { mask: SHARE, value: 0 })),
    }
}

fn project_time(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let (look, lines) = measured(options, beside);
    series::chart(look, &lines, slice, hour)
}

fn step_time(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let (look, lines) = measured(options, beside);
    series::step(look, &lines, slice, model, gains, hour)
}

pub static TIME: View = View {
    kind: "equipment-stockpile",
    view: "time",
    title: "Equipment Stockpile",
    label: "Over Time",
    family: Family::TimeChart,
    reads: TIME_READS,
    options: TIME_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::TimeChart(Stepping { project: project_time, step: step_time, trailing: |_| None }),
};
