use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::log::LogProgram;
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::TextValue;
use widget_data::model::{Cell, Valid};
use widget_models::table::{TableBuilder, TableModel, Who};

use crate::peace_log::{self, PEACE_LOG};

pub const EMPTY: &str = "No Matching Peace Deals";
pub const EMPTY_UNFILTERED: &str = "No Peace Deals";
const NOT_TEXT: &str = "The log holds no text here";

fn filter(options: &Options) -> Option<Filter> {
    views::log::countries(&PEACE_LOG, "country", options, COUNTRIES.name)
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(NOT_TEXT)),
    }
}

fn who(name: &Cell, art: &Cell) -> Option<Who> {
    if matches!(name, Cell::Empty) {
        return None;
    }
    let who = Who::new(text(name));
    Some(match art {
        Cell::Art(art) => who.art(art.clone()),
        _ => who,
    })
}

fn sides(cells: &[Cell]) -> Vec<Who> {
    who(&cells[peace_log::WINNER], &cells[peace_log::WINNER_ART]).into_iter().chain(who(&cells[peace_log::LOSER], &cells[peace_log::LOSER_ART])).collect()
}

pub fn peace_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let kind = t.text("kind", "Kind").keep().id();
    let parties = t.flags("sides", "Sides").id();
    let terms = t.text("terms", "Terms").inapplicable("No Terms").id();
    t.title(PEACE_LOG.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let when = |cell: &Cell, fallback: i32| match cell {
            Cell::Int(at) => i32::try_from(*at).unwrap_or(fallback),
            _ => fallback,
        };
        let at = when(&o.cells[peace_log::DATE], o.born);
        let r = t.row(&key).hour(at).at(date, at).text(kind, text(&o.cells[peace_log::KIND])).flags(parties, sides(&o.cells)).text(terms, text(&o.cells[peace_log::TERMS]));
        if !o.children.is_empty() {
            r.branch();
        }
        for (n, child) in o.children.iter().enumerate() {
            let cells = &child.cells;
            t.row(&format!("{key}/{n}"))
                .parent(&key)
                .hour(child.hour)
                .at(date, child.hour)
                .text(kind, text(&cells[peace_log::KIND]))
                .flags(parties, sides(cells))
                .text(terms, text(&cells[peace_log::TERMS]));
        }
    }
    t.counted(page.total, "Peace Deal", "Peace Deals");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let chosen = options.countries(COUNTRIES.name);
        let why = match chosen.len() {
            _ if !page.gaps.is_empty() => None,
            0 => Some("No peace deal has been made".to_owned()),
            1 => chosen.first().and_then(|tag| views::series::Labels::of(beside).tag_name(tag)).map(|name| format!("{name} has made no peace deal")),
            _ => None,
        };
        t.empty_matching(EMPTY, EMPTY_UNFILTERED, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "peace-deals",
    view: "default",
    title: "Peace Deals",
    group: "Diplomacy",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &PEACE_LOG, params: &[] }],
    options: &[views::log::SEARCH, COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: peace_table, filter, sift: views::log::searched })),
};
