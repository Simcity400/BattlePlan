use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_data::{Direction, Format, TextValue, Value};
use widget_models::table::{TableBuilder, TableModel, TipLine};

use crate::repairs::{ON_PORT, REPAIRS};
use crate::yards_view::{SHIP_KEYS, absent, bar_figure, chosen, columns, number, ship_tips, text, tree, value, who, withheld};

pub const CHOOSE: &str = "Choose a country to see its dockyards.";
const MISSING: &str = "Repair ports were not recorded";

fn summary(waiting: Option<i128>, used: Option<i128>, limit: Option<i128>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(waiting) = waiting.filter(|&n| n > 0) {
        parts.push(format!("{waiting} Waiting"));
    }
    if let (Some(used), Some(limit)) = (used, limit) {
        parts.push(format!("{used} Of {limit} Dockyards In Use"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub fn table(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let t = &state.table;
    let c = columns(t, &["country", "parent", "name", "art", "strength", "priority", "dockyards", "limit", "waiting"], MISSING).map_err(views::not_recorded)?;
    let ship = columns(t, &SHIP_KEYS, MISSING).map_err(views::not_recorded)?;
    let mine = chosen(t, c[0], tag)?;
    let is_country = |row: usize| !t.rows()[row].key.as_str().contains('/');
    let rows = tree(t, &mine, c[1], |row| !is_country(row));
    let mut b = TableBuilder::new(hour);
    b.noun("Port", "Ports");
    let name = b.who("name", "Port").pinned().id();
    let waiting = b.figure("waiting", "Ships Waiting", Format::Integer).absent(absent()).id();
    let order = b.figure("priority-order", "Repair Policy", Format::Integer).absent(absent()).hidden().keep().unsortable().id();
    let priority = b.text("priority", "Repair Policy").sort_by(order).id();
    let dockyards = b.figure("dockyards", "Repair Dockyards", Format::Integer).absent(absent()).unit("Dockyards").id();
    let strength = b.figure("strength", "Strength", Format::Progress).absent(absent()).bars().id();
    b.sort(waiting, Direction::Descending);
    if let Some(why) = withheld(population, "repair port") {
        b.warn(&why);
    }
    if let Some(&country) = mine.iter().find(|&&row| is_country(row))
        && let Some(title) = summary(number(t, country, c[8]), number(t, country, c[6]), number(t, country, c[7]))
    {
        b.title(&title);
        b.pane("queue", TextValue::Known(widget_data::Text::new(title).expect("a repair summary")), None);
    }
    let parents: std::collections::HashSet<&str> = rows.iter().filter_map(|(_, under)| under.as_deref()).collect();
    let idle = |row: usize, column: usize| number(t, row, column) == Some(0);
    let rows: Vec<_> = rows.iter().filter(|(row, under)| under.is_some() || parents.contains(t.rows()[*row].key.as_str()) || !(idle(*row, c[8]) && number(t, *row, c[6]).is_none_or(|used| used == 0))).cloned().collect();
    if rows.is_empty() {
        b.empty("No Repairs");
    }
    for (row, under) in rows {
        let on_port = |shown: Value| if under.is_some() { Value::NotApplicable(reason(ON_PORT)) } else { shown };
        let word = if under.is_some() { TextValue::NotApplicable(reason(ON_PORT)) } else { text(t, row, ship[6]) };
        let mut r = b
            .row(t.rows()[row].key.as_str())
            .who(name, who(t, row, c[2], c[3]))
            .value(waiting, on_port(value(t, row, c[8])))
            .value(order, value(t, row, c[5]))
            .text(priority, word)
            .value(dockyards, value(t, row, c[6]))
            .figure(strength, bar_figure(value(t, row, c[4])));
        r = match under {
            Some(port) => r.parent(&port).tips(ship_tips(t, row, &ship)),
            None => r.tips(vec![
                TipLine::text("Repair policy", text(t, row, ship[6])).divider().of_column("priority"),
                TipLine::value("Ships waiting", value(t, row, c[8]), Format::Integer).of_column("waiting"),
            ]),
        };
        r.country(tag);
    }
    b.build().map_err(views::not_built)
}

fn program(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(options, state, population, hour)
}

pub static TABLE: View = View {
    kind: "dockyards-and-repairs",
    view: "default",
    title: "Dockyards & Repairs",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &REPAIRS, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
