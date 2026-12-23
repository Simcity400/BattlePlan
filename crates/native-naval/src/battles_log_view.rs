use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::log_sift::Sift;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::log::{LogProgram, Sort};
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, TipTone, Tone, Who};

use crate::battles_log::{
    BATTLES_LOG, COL_ATTACKER, COL_ATTACKER_CONVOYS, COL_ATTACKER_CONVOYS_SUNK, COL_ATTACKER_IC, COL_ATTACKER_SHIPS, COL_ATTACKER_SUNK, COL_BATTLE, COL_DATE, COL_DEFENDER,
    COL_DEFENDER_CONVOYS, COL_DEFENDER_CONVOYS_SUNK, COL_DEFENDER_IC, COL_DEFENDER_SHIPS, COL_DEFENDER_SUNK, COL_RESULT, KEY_COUNTRY, STATUS_ATTACKER_WON, STATUS_DEFENDER_WON,
    STATUS_ONGOING,
};

pub const DETAIL: &str = "battle:naval";

const READS: &[Read] = &[Read { dataset: &BATTLES_LOG, params: &[] }, HOLDERS];

const TOTAL_IC: &str = "total_ic";
const ORDER: OptionSpec = OptionSpec {
    name: views::log::ORDER,
    label: "Sort By",
    kind: OptionKind::Choice { choices: &[(TOTAL_IC, "IC Lost"), (views::log::DATE, "Date")], default: TOTAL_IC },
};
const SORTS: &[Sort] = &[
    Sort { choice: TOTAL_IC, shown: TOTAL_IC, stored: COL_ATTACKER_IC, descending: true, countries: false },
    Sort { choice: views::log::DATE, shown: "date", stored: COL_DATE, descending: true, countries: false },
];

pub const EMPTY: &str = "No Naval Battles";
pub const SIDES: [&str; 2] = ["Atk", "Def"];

fn none(value: &Value) -> bool {
    matches!(value, Value::Zero) || value.measured().is_some_and(|v| v == Fixed::ZERO)
}

fn convoy_tips(side: &str, convoys: &Cell, sunk: &Cell) -> Vec<TipLine> {
    let (convoys, sunk) = (value(convoys), value(sunk));
    if none(&convoys) && none(&sunk) {
        return Vec::new();
    }
    vec![TipLine::value(format!("Convoys ({side})"), convoys, Format::Integer), TipLine::value(format!("Convoys Sunk ({side})"), sunk, Format::Integer).tone(TipTone::Negative)]
}
const MISSING_CELL: &str = "The naval battles log holds no reading here";

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&BATTLES_LOG, KEY_COUNTRY, options, COUNTRY.name)
}

fn sift(options: &Options, beside: &Beside<'_>) -> Sift {
    let mut sift = views::log::searched(options, beside);
    sift.order = views::log::ordered(SORTS, options, beside).map(|order| {
        if order.column == COL_ATTACKER_IC as u8 { order.plus(COL_DEFENDER_IC as u8) } else { order }
    });
    sift
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(MISSING_CELL)),
    }
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(v) => v.clone(),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        _ => Value::NotRecorded(reason(MISSING_CELL)),
    }
}

fn who_at(labels: &Labels, cell: &Cell, at_hour: i32) -> Option<Who> {
    match cell {
        Cell::Int(slot) => {
            let (name, paint, art) = labels.who_at(u64::try_from(*slot).ok()?, at_hour);
            let who = Who::new(name);
            let who = match paint {
                Some(Paint::Role(_)) | None => who,
                Some(paint) => who.paint(paint),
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

fn led_by(cell: &Cell, chosen: &Filter) -> bool {
    matches!(cell, Cell::Int(slot) if u64::try_from(*slot).is_ok_and(|slot| chosen.contains(slot)))
}

pub const WON: &str = "Won";
pub const LOST: &str = "Lost";

fn outcome(won: bool) -> (TextValue, Tone) {
    let (word, tone) = if won { (WON, Tone::Positive) } else { (LOST, Tone::Negative) };
    (TextValue::Known(Text::new(word).expect("a fixed word is text")), tone)
}

fn status_cell(cells: &[Cell], chosen: Option<&Filter>) -> (Status, bool) {
    let word = text(&cells[COL_RESULT]);
    let led = |at: usize| chosen.is_some_and(|chosen| led_by(&cells[at], chosen));
    let followed = |won: bool| {
        let (word, tone) = outcome(won);
        (word, if won { StatusMark::Won } else { StatusMark::Lost }, tone)
    };
    let (word, mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(STATUS_ONGOING) => return (Status { word, mark: StatusMark::Half, tone: Tone::Accent }, true),
        Some(won @ (STATUS_ATTACKER_WON | STATUS_DEFENDER_WON)) => match (led(COL_ATTACKER), led(COL_DEFENDER)) {
            (true, false) => followed(won == STATUS_ATTACKER_WON),
            (false, true) => followed(won == STATUS_DEFENDER_WON),
            _ => (word, StatusMark::Fill, Tone::Plain),
        },
        _ => return (Status { word, mark: StatusMark::Outline, tone: Tone::Grey }, false),
    };
    (Status { word, mark, tone }, false)
}

pub(crate) fn battles_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let chosen = filter(options);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let countries = t.flags("countries", "Attacker And Defender").led().id();
    let battle = t.text("battle", "Battle").id();
    let ic = Format::Number(NumberFormat::new(1));
    let total_ic = t.figure(TOTAL_IC, "IC Lost", ic.clone()).tone(Tone::Negative).keep().id();
    let ic_lost = t.pair("ic_lost", "IC Lost By Side", ic, SIDES.into()).tone(Tone::Negative).optional().id();
    let ships_sunk = t.pair("ships_sunk", "Ships Sunk", Format::Integer, SIDES.into()).tone(Tone::Negative).id();
    let ships = t.pair("ships", "Ships", Format::Integer, SIDES.into()).id();
    let result = t.status("result", "Result").optional().widest(&[WON, LOST]).id();
    t.title(BATTLES_LOG.title);
    views::log::stored(&mut t, SORTS, options);

    views::log::gaps(&mut t, page);

    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let battle_hour = match cells[COL_DATE] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
            _ => o.born,
        };
        let atk_who = who_at(&labels, &cells[COL_ATTACKER], battle_hour);
        let def_who = who_at(&labels, &cells[COL_DEFENDER], battle_hour);
        let mut flags = Vec::with_capacity(2);
        flags.extend(atk_who);
        flags.extend(def_who);
        let mut tips = convoy_tips(SIDES[0], &cells[COL_ATTACKER_CONVOYS], &cells[COL_ATTACKER_CONVOYS_SUNK]);
        tips.extend(convoy_tips(SIDES[1], &cells[COL_DEFENDER_CONVOYS], &cells[COL_DEFENDER_CONVOYS_SUNK]));
        if let Some(first) = tips.first_mut() {
            *first = first.clone().divider();
        }

        let atk_sunk = value(&cells[COL_ATTACKER_SUNK]);
        let def_sunk = value(&cells[COL_DEFENDER_SUNK]);

        let atk_ic = value(&cells[COL_ATTACKER_IC]);
        let def_ic = value(&cells[COL_DEFENDER_IC]);
        let lost = Value::sum([&atk_ic, &def_ic]).unwrap_or_else(|_| Value::NotRecorded(reason("The combined IC loss is too large to show")));

        let atk_ships = value(&cells[COL_ATTACKER_SHIPS]);
        let def_ships = value(&cells[COL_DEFENDER_SHIPS]);

        let (status, is_live) = status_cell(cells, chosen.as_ref());
        let r = t
            .row(&key)
            .hour(battle_hour)
            .at(date, battle_hour)
            .flags(countries, flags)
            .text(battle, text(&cells[COL_BATTLE]))
            .value(total_ic, lost)
            .pair(ships_sunk, atk_sunk, def_sunk, Vec::new())
            .pair(ic_lost, atk_ic, def_ic, Vec::new())
            .pair(ships, atk_ships, def_ships, Vec::new())
            .status(result, status)
            .tips(tips);
        let r = match crate::battles_log::battle_key(o) {
            Some(battle) => r.detail(DETAIL, "Naval Battle", &format!("{}@{}.{}", battle.encode(), o.born, o.id)),
            None => r,
        };
        if is_live {
            r.live();
        }
    }

    t.counted(page.total, "Battle", "Battles");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty(EMPTY);
    }
    t.build().map_err(views::not_built)
}

pub(crate) static NAVAL_BATTLES: View = View {
    kind: "naval-battles",
    view: "default",
    title: "Naval Battles",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, COUNTRY, ORDER, views::log::REVERSED],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: battles_table, filter, sift })),
};
