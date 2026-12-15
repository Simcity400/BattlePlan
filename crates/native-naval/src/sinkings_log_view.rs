use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use game_model::battle_link::OccurrenceId;
use game_model::naval_battle::encode_sinking_subject;
use views::common::COUNTRY;
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::date::{format_date_time, format_day};
use widget_data::{Text, TextValue};
use widget_models::table::{TableBuilder, TableModel, TipLine, Who};

use crate::sinkings_log::{COL_ART, COL_ATTACKER, COL_CAUSE, COL_CLASS, COL_DATE, COL_SEA_ZONE, COL_SHIP, COL_VICTIM, KEY_COUNTRY, SINKINGS_LOG};

pub const DETAIL: &str = "battle:sinking";

const READS: &[Read] = &[Read { dataset: &SINKINGS_LOG, params: &[] }, HOLDERS];

pub const EMPTY: &str = "No Ships Sunk";
const MISSING_CELL: &str = "The sinkings log holds no text here";
pub const FIRST_RECORDED: &str = "First recorded";
pub const SUNK_BY_OWNER: &str = "Sunk By \u{2192} Owner";
pub const SUNK_BY_OWNER_SHORT: &str = "By \u{2192} Of";

fn first_recorded(born: i32) -> TextValue {
    Text::new(format_date_time(born)).map_or_else(|_| TextValue::NotRecorded(reason(MISSING_CELL)), TextValue::Known)
}

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&SINKINGS_LOG, KEY_COUNTRY, options, COUNTRY.name)
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(MISSING_CELL)),
    }
}

fn who_at(labels: &Labels, cell: &Cell, at_hour: i32) -> Option<Who> {
    match cell {
        Cell::Int(slot) => {
            let (name, paint, art) = labels.who_at(u64::try_from(*slot).ok()?, at_hour);
            let who = Who::new(name);
            let who = match paint {
                Some(paint) => who.paint(paint),
                None => who,
            };
            Some(match art {
                Some(art) => who.art(art),
                None => who,
            })
        }
        Cell::Text(text) => Some(Who::new(text.clone())),
        _ => None,
    }
}

pub fn sinkings_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let countries = t.flags("countries", SUNK_BY_OWNER).short(SUNK_BY_OWNER_SHORT).led().id();
    let ship = t.who("ship", "Ship").id();
    let class = t.text("class", "Class").id();
    let sea_zone = t.text("sea_zone", "Sea Zone").id();
    let cause = t.text("cause", "Cause").id();
    t.title(SINKINGS_LOG.title);

    views::log::gaps(&mut t, page);

    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let sink_hour = match cells[COL_DATE] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
            _ => o.born,
        };
        let mut flags = Vec::with_capacity(2);
        flags.extend(who_at(&labels, &cells[COL_ATTACKER], sink_hour));
        flags.extend(who_at(&labels, &cells[COL_VICTIM], sink_hour));
        let item = match &cells[COL_ART] {
            Cell::Art(art) => Who::new(text(&cells[COL_SHIP])).art(art.clone()),
            _ => Who::new(text(&cells[COL_SHIP])),
        };
        let subject = encode_sinking_subject(sink_hour, OccurrenceId { born: o.born, id: o.id });
        let later = (format_day(o.born) != format_day(sink_hour)).then(|| TipLine::text(FIRST_RECORDED, first_recorded(o.born)));
        t.row(&key)
            .hour(sink_hour)
            .at(date, sink_hour)
            .flags(countries, flags)
            .who(ship, item)
            .text(class, text(&cells[COL_CLASS]))
            .text(sea_zone, text(&cells[COL_SEA_ZONE]))
            .text(cause, text(&cells[COL_CAUSE]))
            .tips(later.into_iter().collect())
            .detail(DETAIL, "Ship Sunk", &subject);
    }

    t.counted(page.total, "Sunk", "Sunk");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, COUNTRY.name, beside, page, str::to_owned, crate::mines_view::EVERY_COUNTRY);
        t.empty(EMPTY, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static SHIPS_SUNK: View = View {
    kind: "ships-sunk",
    view: "default",
    title: "Ships Sunk",
    group: "Navy",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, COUNTRY],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: sinkings_table, filter, sift: views::log::searched })),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::log::{Birth, Occurrence};
    use dataset::log_read::{Ask, Cost, Page, Row as LogRow};
    use views::{OptionValue, Side};
    use widget_data::model::{Column, Paint, RowKey, Table};
    use widget_data::Text;

    use super::*;
    use crate::sinkings_log::COL_COUNTRY;

    fn known(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn holders() -> Arc<State> {
        let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        table
            .push(
                RowKey::from("KQA#1"),
                vec![known("Aldenmark"), Cell::Paint(Paint::Series(1)), Cell::Art(dataset::art::flag(["KQA"], "KQA")), known("KQA")],
            )
            .unwrap();
        table
            .push(
                RowKey::from("KQB#2"),
                vec![known("Bexholm"), Cell::Paint(Paint::Series(2)), Cell::Art(dataset::art::flag(["KQB"], "KQB")), known("KQB")],
            )
            .unwrap();
        Arc::new(dataset::testing::holders_of(&State::new(table), 0))
    }

    #[test]
    fn ships_sunk_view_projects_rows_holders_gaps_and_country_filter() {
        assert_eq!(SHIPS_SUNK.hosted(), Ok(()));
        let page = Page {
            hour: 10,
            ask: Ask { offset: 0, limit: 10, filter: None, sift: Default::default() },
            total: 1,
            bounded: true,
            gaps: vec![dataset::log::Run::new(4, 5, dataset::stream::Dark::Blind(Arc::from("blind hour")))],
            light: None,
            cost: Cost::default(),
            rows: vec![LogRow {
                position: 0,
                occurrence: Occurrence::of(
                    2,
                    Birth {
                        id: 0,
                        index: vec![(COL_COUNTRY as u8, 1), (COL_COUNTRY as u8, 2)],
                        cells: vec![
                            Cell::Int(2),
                            known("KNS Solvik"),
                            known("Corveta"),
                            Cell::Art(dataset::art::sprite("GFX_unit_zz_corveta_icon_medium", "zz_corveta")),
                            Cell::Int(1),
                            Cell::Int(2),
                            known("Sea zone 42"),
                            known("Sunk by BNS Valkor"),
                            Cell::Empty,
                            Cell::Key(RowKey::new("combat-ref:77")),
                        ],
                        children: Vec::new(),
                    },
                ),
            }],
        };
        let sides = [Side::Read(holders())];
        let beside = Beside::new(SHIPS_SUNK.beside(), &sides);
        let options = SHIPS_SUNK.options([]).unwrap();
        let model = sinkings_table(&options, &page, &beside, 10).unwrap();
        assert_eq!(model.rows().len(), 1);
        assert_eq!(model.spec().gaps.len(), 1);
        assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "1 Sunk"));
        let countries_col = model.column("countries").unwrap();
        let flags_text = widget_models::table::exact_text(&model, 0, countries_col);
        assert!(flags_text.contains("Bexholm") && flags_text.contains("Aldenmark"), "{flags_text}");
        assert!(model.rows().info(0).tips.is_empty(), "a sinking recorded the day it happened needs no word on when it was recorded");
        let mut later = page;
        later.rows[0].occurrence.born = 50;
        let model_later = sinkings_table(&options, &later, &beside, 60).unwrap();
        let tips: Vec<(&str, &widget_models::table::TipFigure)> = model_later.rows().info(0).tips.iter().map(|line| (&*line.label, &line.figure)).collect();
        assert_eq!(tips, [(FIRST_RECORDED, &widget_models::table::TipFigure::Text(TextValue::Known(Text::new(format_date_time(50)).unwrap())))], "one the recording first listed on a later day gives the hour it was first recorded");
        let detail = model.rows().info(0).detail.clone().expect("a sinking row opens the sinking window");
        assert_eq!((&*detail.detail, &*detail.subject), (DETAIL, "sinking:2@2.0"));

        let opts_filter = SHIPS_SUNK.options([(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from("KQA#1"))))]).unwrap();
        assert_eq!(filter(&opts_filter), Some(Filter::one(COL_COUNTRY as u8, 1)));
    }
}
