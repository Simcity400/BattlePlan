use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Table, Valid};
use widget_data::format::format_shown;
use widget_data::{Bound, Direction, Fixed, Format, Text, TextValue, Value};
use widget_models::table::{BarsMode, Figure, Kind, TableBuilder, TableModel, TipLine, Who};

use crate::chosen;
use crate::equipment_view::fraction;
use crate::training::TRAINING_QUEUE;

const CHOOSE: &str = "Choose a country to see its training queue.";
const MISSING: &str = "The training queue was not recorded";
const PARALLEL: &str = "Parallel divisions in training";
const WAVES: &str = "Serial waves remaining";
const CONTINUOUS: &str = "Continuous";
const PRIORITY: &str = "Equipment priority";
const EXILE: &str = "Government in exile";
pub const LOCATION: &str = "Location";
const CLOSED: &str = "Closed";
const YES: &str = "Yes";
pub const EQUIPMENT: &str = "Equipment";
pub const NEEDED: &str = "needed";

pub fn queue(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = chosen::tag(options)?;
    let t = &state.table;
    let c: Vec<usize> = ["country", "parent", "name", "counter", "divisions", "training", "equipment", "manpower", "needed", "priority", "ordinal", "waves", "closed", "exile", "location", "held", "need"].iter().map(|key| t.column(key).ok_or_else(|| MISSING.to_owned())).collect::<Result<_, _>>().map_err(views::not_recorded)?;
    let chosen_rows = chosen::rows(t, c[0], tag)?;
    let parent_of = |row: usize| chosen::text(t, row, c[1]).text().map(|p| p.as_str().to_owned());
    let place = |row: usize| (chosen::number(t, row, c[10]).is_none(), chosen::number(t, row, c[10]), t.rows()[row].key.as_str().to_owned());
    let mut orders: Vec<usize> = chosen_rows.iter().copied().filter(|&row| parent_of(row).is_none()).collect();
    orders.sort_by_key(|&row| place(row));
    let mut rows = Vec::with_capacity(chosen_rows.len());
    for order in orders {
        rows.push(order);
        let key = t.rows()[order].key.as_str();
        let mut lines: Vec<usize> = chosen_rows.iter().copied().filter(|&row| parent_of(row).as_deref() == Some(key)).collect();
        lines.sort_by_key(|&row| (chosen::value(t, row, c[5]).measured().is_none(), chosen::value(t, row, c[5]).measured(), place(row)));
        rows.extend(lines);
    }
    let mut b = TableBuilder::new(hour);
    let who = b.who("division", "Division").pinned().id();
    let training = b.figure("training", "Training", Format::Progress).absent(chosen::absent()).bars().id();
    let equipment = b.figure("equipment", "Equipment", Format::Progress).absent(chosen::absent()).bars().id();
    let manpower = b.figure_as("manpower", "Manpower", Format::Integer, Kind::OutOf).absent(chosen::absent()).id();
    let priority = b.text("priority", "Priority").hidden().id();
    b.sort(training, Direction::Ascending);
    b.bars(BarsMode::All);
    b.density(widget_models::table::Density::Comfortable);
    let divisions = rows.iter().filter(|&&row| parent_of(row).is_some()).count();
    if divisions > 0 {
        b.counted(divisions as u64, "Division", "Divisions");
    }
    let withheld = chosen::withheld(population, "training order");
    if let Some(why) = &withheld {
        b.warn(why);
    }
    if rows.is_empty() {
        let why = views::series::Labels::of(beside).tag_name(tag).filter(|_| withheld.is_none());
        b.empty("No Divisions In Training", why.as_deref());
    }
    let mut first = true;
    let progress_bar = |value: Value| match &value {
        Value::NotApplicable(_) => Figure::of(value),
        _ => Figure::of(value.clone()).bar(fraction(&value)),
    };
    for row in rows {
        let parent = chosen::text(t, row, c[1]).text().map(|p| p.as_str().to_owned());
        let mut name = Who::new(chosen::text(t, row, c[2]));
        if let Cell::Art(art) = t.cell(row, c[3]) {
            name = name.art(art.clone());
        }
        if parent.is_none()
            && let Some(n) = chosen::number(t, row, c[4])
        {
            let key = t.rows()[row].key.as_str();
            let trained = chosen_rows.iter().filter(|&&line| parent_of(line).as_deref() == Some(key)).map(|&line| chosen::value(t, line, c[5]));
            name = name.note(&order_note(n, trained));
        }
        let train_bar = progress_bar(chosen::value(t, row, c[5]));
        let equip_bar = progress_bar(chosen::value(t, row, c[6]));
        let men = Figure::of(chosen::value(t, row, c[7])).out_of(chosen::value(t, row, c[8]));
        let prio = chosen::text(t, row, c[9]);
        let tips = if parent.is_none() {
            order_tips(t, row, &c, &prio)
        } else {
            let key = t.rows()[row].key.as_str();
            let mut needs: Vec<usize> = chosen_rows.iter().copied().filter(|&need| parent_of(need).as_deref() == Some(key)).collect();
            needs.sort_by_key(|&need| place(need));
            division_tips(t, &needs, &c, &chosen::value(t, row, c[6]))
        };
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, name).figure(training, train_bar).figure(equipment, equip_bar).figure(manpower, men).text(priority, prio).tips(tips);
        match parent {
            Some(parent) => r = r.parent(&parent),
            None if first => {
                r = r.open();
                first = false;
            }
            None => r = r.branch(),
        }
        r.country(tag);
    }
    b.build().map_err(views::not_built)
}

fn order_note(divisions: i128, trained: impl Iterator<Item = Value>) -> String {
    let count = format!("{divisions} {}", if divisions == 1 { "Division" } else { "Divisions" });
    let measured: Vec<Fixed> = trained.filter_map(|v| v.measured()).collect();
    let shown = |v: Fixed| format_shown(v, &Format::Progress).ok();
    let range = match (measured.iter().min().copied().and_then(shown), measured.iter().max().copied().and_then(shown)) {
        (Some(low), Some(high)) if low == high => Some(low),
        (Some(low), Some(high)) => Some(format!("{low}\u{2013}{high}")),
        _ => None,
    };
    match range {
        Some(range) => format!("{count} \u{b7} {range}"),
        None => count,
    }
}

fn order_tips(t: &Table, row: usize, c: &[usize], priority: &TextValue) -> Vec<TipLine> {
    let mut tips = vec![TipLine::value(PARALLEL, chosen::value(t, row, c[4]), Format::Integer).divider()];
    tips.push(match chosen::value(t, row, c[11]) {
        waves if waves.measured().is_some_and(Fixed::is_negative) => TipLine::text(WAVES, Text::new(CONTINUOUS).map_or_else(|_| TextValue::NotRecorded(chosen::absent()), TextValue::Known)),
        waves => TipLine::value(WAVES, waves, Format::Integer),
    });
    tips.push(TipLine::text(LOCATION, chosen::text(t, row, c[14])));
    tips.push(TipLine::text(PRIORITY, priority.clone()));
    if let Cell::Text(exile) = t.cell(row, c[13]) {
        tips.push(TipLine::text(EXILE, exile.clone()));
    }
    if chosen::number(t, row, c[12]).is_some_and(|closed| closed != 0) {
        tips.push(TipLine::text(CLOSED, Text::new(YES).map_or_else(|_| TextValue::NotRecorded(chosen::absent()), TextValue::Known)));
    }
    tips
}

fn whole(value: &Value) -> Option<String> {
    let units = value.measured()?.trunc();
    format_shown(Fixed::integer(units), &Format::Integer).ok()
}

fn division_tips(t: &Table, needs: &[usize], c: &[usize], fill: &Value) -> Vec<TipLine> {
    if needs.is_empty() {
        return match fill {
            Value::NotRecorded(why) => vec![TipLine::text(EQUIPMENT, TextValue::NotRecorded(why.clone())).divider()],
            _ => Vec::new(),
        };
    }
    let mut tips = Vec::with_capacity(needs.len());
    for &row in needs {
        let name = chosen::text(t, row, c[2]);
        let label = name.text().map_or(EQUIPMENT, |name| name.as_str());
        let (held, need) = (chosen::value(t, row, c[15]), chosen::value(t, row, c[16]));
        let shown = match (whole(&held), whole(&need), &held) {
            (Some(held), Some(need), _) => Text::new(format!("{held} / {need}")).map_or_else(|_| TextValue::NotRecorded(chosen::absent()), TextValue::Known),
            (None, Some(need), Value::NotRecorded(why)) => match Text::new(format!("{need} {NEEDED}")) {
                Ok(text) => TextValue::Partial { text, reason: why.clone(), bound: Bound::Partial },
                Err(_) => TextValue::NotRecorded(why.clone()),
            },
            _ => TextValue::NotRecorded(chosen::absent()),
        };
        let line = TipLine::text(label, shown);
        tips.push(if tips.is_empty() { line.divider() } else { line });
    }
    tips
}

fn program(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    queue(options, state, population, beside, hour)
}

pub static TABLE: View = View {
    kind: "training-queue",
    view: "default",
    title: "Training Queue",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &TRAINING_QUEUE, params: &[] }, views::series::HOLDERS],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
