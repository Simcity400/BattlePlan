use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_data::{Direction, Format, NumberFormat};
use widget_models::table::{TableBuilder, TableModel, TipLine};

use crate::refits::REFITS;
use crate::yards_view::{SHIP_KEYS, absent, bar_figure, chosen, columns, number, plural, ship_tips, tree, value, who, withheld};

fn ic() -> Format {
    Format::Number(NumberFormat::new(2).unit("IC"))
}

pub const CHOOSE: &str = "Choose a country to see its refits.";
const MISSING: &str = "Refits were not recorded";

pub fn table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let t = &state.table;
    let c = columns(t, &["country", "parent", "name", "art", "progress", "strength", "dockyards"], MISSING).map_err(views::not_recorded)?;
    let amounts = columns(t, &["done", "cost", "remaining", "ships"], MISSING).map_err(views::not_recorded)?;
    let ship = columns(t, &SHIP_KEYS, MISSING).map_err(views::not_recorded)?;
    let rows = tree(t, &chosen(t, c[0], tag)?, c[1], |_| true);
    let mut b = TableBuilder::new(hour);
    let name = b.who("name", "Refit To").pinned().id();
    let progress = b.figure("progress", "Progress", Format::Progress).absent(absent()).bars().id();
    let strength = b.figure("strength", "Strength", Format::Progress).absent(absent()).bars().id();
    let dockyards = b.figure("dockyards", "Dockyards", Format::Integer).absent(absent()).id();
    b.sort(progress, Direction::Descending);
    let held_back = withheld(population, "refit line");
    if let Some(why) = &held_back {
        b.warn(why);
    }
    let lines: Vec<usize> = rows.iter().filter(|(_, parent)| parent.is_none()).map(|&(row, _)| row).collect();
    if lines.is_empty() {
        let why = views::series::Labels::of(beside).tag_name(tag).filter(|_| held_back.is_none()).map(|name| format!("{name} \u{b7} {}", widget_data::date::format_day(hour)));
        b.empty("No Refits", why.as_deref());
    }
    let total = lines.iter().try_fold(0i128, |sum, &row| number(t, row, c[6]).map(|n| sum + n));
    if let Some(total) = total.filter(|_| !lines.is_empty()) {
        b.title(&plural(total, "dockyard", "dockyards"));
    }
    for (row, under) in rows {
        let mut r = b
            .row(t.rows()[row].key.as_str())
            .who(name, who(t, row, c[2], c[3]))
            .figure(progress, bar_figure(value(t, row, c[4])))
            .figure(strength, bar_figure(value(t, row, c[5])))
            .value(dockyards, value(t, row, c[6]));
        r = match under {
            Some(line) => r.parent(&line).tips(ship_tips(t, row, &ship)),
            None => r.tips(vec![
                TipLine::value("Work done", value(t, row, amounts[0]), ic()).divider(),
                TipLine::value("Cost", value(t, row, amounts[1]), ic()),
                TipLine::value("Remaining cost", value(t, row, amounts[2]), ic()),
                TipLine::value("Ships", value(t, row, amounts[3]), Format::Integer),
            ]),
        };
        r.country(tag);
    }
    b.build().map_err(views::not_built)
}

fn program(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(options, state, population, beside, hour)
}

pub static TABLE: View = View {
    kind: "refits",
    view: "default",
    title: "Refits",
    group: "Navy",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &REFITS, params: &[] }, views::series::HOLDERS],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
