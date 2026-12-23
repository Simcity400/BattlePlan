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
use widget_data::date::{format_date_time, same_day};
use widget_data::{Text, TextValue};
use widget_models::table::{TableBuilder, TableModel, TipLine, Who};

use crate::sinkings_log::{COL_ART, COL_ATTACKER, COL_CAUSE, COL_CLASS, COL_DATE, COL_SEA_ZONE, COL_SHIP, COL_VICTIM, KEY_COUNTRY, SINKINGS_LOG, capitalised, combat_ref};

pub const DETAIL: &str = "battle:sinking";

const READS: &[Read] = &[Read { dataset: &SINKINGS_LOG, params: &[] }, HOLDERS];

pub const EMPTY: &str = "No Sinkings";
const MISSING_CELL: &str = "The sinkings log holds no text here";
pub(crate) const FIRST_RECORDED: &str = "First recorded";
pub(crate) const SUNK_BY_OWNER: &str = "Sunk By \u{2192} Owner";
pub(crate) const SUNK_BY_OWNER_SHORT: &str = "By \u{2192} Of";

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

pub(crate) fn sinkings_table(_: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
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
        let later = (!same_day(o.born, sink_hour)).then(|| TipLine::text(FIRST_RECORDED, first_recorded(o.born)));
        let row = t
            .row(&key)
            .hour(sink_hour)
            .at(date, sink_hour)
            .flags(countries, flags)
            .who(ship, item)
            .text(class, text(&cells[COL_CLASS]))
            .text(sea_zone, text(&cells[COL_SEA_ZONE]))
            .text(cause, capitalised(text(&cells[COL_CAUSE])))
            .tips(later.into_iter().collect());
        if combat_ref(o).is_ok() {
            row.detail(DETAIL, "Ship Sunk", &encode_sinking_subject(sink_hour, OccurrenceId { born: o.born, id: o.id }));
        }
    }

    t.counted(page.total, "Sinking", "Sinkings");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty(EMPTY);
    }
    t.build().map_err(views::not_built)
}

pub static SHIPS_SUNK: View = View {
    kind: "ships-sunk",
    view: "default",
    title: "Ships Sunk & Lost",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, COUNTRY],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: sinkings_table, filter, sift: views::log::searched })),
};
