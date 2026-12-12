use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_data::{Direction, Format};
use widget_models::table::{TableBuilder, TableModel, TipLine};

use crate::repairs::REPAIRS;
use crate::yards_view::{SHIP_KEYS, absent, bar_figure, chosen, columns, number, plural, ship_tips, text, tree, value, who, withheld};

pub const CHOOSE: &str = "Choose a country to see its dockyards.";
const MISSING: &str = "Repair ports were not recorded";

fn summary(waiting: Option<i128>, used: Option<i128>, limit: Option<i128>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(waiting) = waiting {
        parts.push(format!("{} waiting", plural(waiting, "ship", "ships")));
    }
    if let (Some(used), Some(limit)) = (used, limit) {
        parts.push(format!("{used} / {limit} repair dockyards in use"));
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
    let strength = b.figure("strength", "Strength", Format::Progress).absent(absent()).bars().id();
    let priority = b.figure("priority", "Repair Priority", Format::Integer).absent(absent()).id();
    let dockyards = b.figure("dockyards", "Dockyards", Format::Integer).absent(absent()).unit("Dockyards").id();
    b.sort(priority, Direction::Descending);
    if let Some(why) = withheld(population, "repair port") {
        b.warn(&why);
    }
    if let Some(&country) = mine.iter().find(|&&row| is_country(row))
        && let Some(title) = summary(number(t, country, c[8]), number(t, country, c[6]), number(t, country, c[7]))
    {
        b.title(&title);
    }
    if rows.is_empty() {
        b.empty("No Repair Ports", None);
    }
    for (row, under) in rows {
        let mut port = who(t, row, c[2], c[3]);
        if under.is_none() && number(t, row, c[8]) == Some(0) {
            port = port.note("No ships waiting");
        }
        let mut r = b
            .row(t.rows()[row].key.as_str())
            .who(name, port)
            .figure(strength, bar_figure(value(t, row, c[4])))
            .value(priority, value(t, row, c[5]))
            .value(dockyards, value(t, row, c[6]));
        r = match under {
            Some(port) => r.parent(&port).tips(ship_tips(t, row, &ship)),
            None => r.tips(vec![
                TipLine::text("Repair policy", text(t, row, ship[6])).divider(),
                TipLine::value("Ships waiting", value(t, row, c[8]), Format::Integer),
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
    group: "Navy",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &REPAIRS, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
