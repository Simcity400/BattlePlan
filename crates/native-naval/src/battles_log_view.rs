use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::battles_log::{
    BATTLES_LOG, COL_ATTACKER, COL_ATTACKER_CONVOYS, COL_ATTACKER_CONVOYS_SUNK, COL_ATTACKER_IC, COL_ATTACKER_SHIPS, COL_ATTACKER_SUNK, COL_BATTLE, COL_DATE, COL_DEFENDER,
    COL_DEFENDER_CONVOYS, COL_DEFENDER_CONVOYS_SUNK, COL_DEFENDER_IC, COL_DEFENDER_SHIPS, COL_DEFENDER_SUNK, COL_RESULT, KEY_COUNTRY, STATUS_ATTACKER_WON, STATUS_DEFENDER_WON,
    STATUS_ONGOING,
};

pub const DETAIL: &str = "battle:naval";

const READS: &[Read] = &[Read { dataset: &BATTLES_LOG, params: &[] }, HOLDERS];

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
    vec![TipLine::value(format!("Convoys ({side})"), convoys, Format::Integer), TipLine::value(format!("Convoys Sunk ({side})"), sunk, Format::Integer)]
}
const MISSING_CELL: &str = "The naval battles log holds no reading here";

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&BATTLES_LOG, KEY_COUNTRY, options, COUNTRY.name)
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

pub fn battles_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let chosen = filter(options);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let countries = t.flags("countries", "Attacker And Defender").led().id();
    let battle = t.text("battle", "Battle").id();
    let ships_sunk = t.pair("ships_sunk", "Ships Sunk", Format::Integer, ("Atk", "Def")).id();
    let ic_lost = t.pair("ic_lost", "IC Lost", Format::Number(NumberFormat::new(1)), ("Atk", "Def")).id();
    let ships = t.pair("ships", "Ships", Format::Integer, ("Atk", "Def")).id();
    let result = t.status("result", "Result").keep().widest(&[WON, LOST]).id();
    t.title(BATTLES_LOG.title);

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

        let atk_ships = value(&cells[COL_ATTACKER_SHIPS]);
        let def_ships = value(&cells[COL_DEFENDER_SHIPS]);

        let (status, is_live) = status_cell(cells, chosen.as_ref());
        let r = t
            .row(&key)
            .hour(battle_hour)
            .at(date, battle_hour)
            .flags(countries, flags)
            .text(battle, text(&cells[COL_BATTLE]))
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
        let why = views::log::none(options, COUNTRY.name, beside, page, str::to_owned, crate::mines_view::EVERY_COUNTRY);
        t.empty(EMPTY, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static NAVAL_BATTLES: View = View {
    kind: "naval-battles",
    view: "default",
    title: "Naval Battles",
    group: "Navy",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, COUNTRY],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: battles_table, filter, sift: views::log::searched })),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::log::{Birth, Occurrence};
    use dataset::log_read::{Ask, Cost, Page, Row as LogRow};
    use views::{OptionValue, Side};
    use widget_data::model::{Column, RowKey, Table};
    use widget_data::Text;

    use super::*;
    use crate::battles_log::{COL_COUNTRY, FIXED5};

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
    fn naval_battles_view_projects_pairs_holders_live_status_gaps_and_filter() {
        assert_eq!(NAVAL_BATTLES.hosted(), Ok(()));
        let zero = Cell::Value(Value::known(Fixed::ZERO));
        let one = Cell::Value(Value::known(Fixed::integer(1)));
        let two = Cell::Value(Value::known(Fixed::integer(2)));
        let ic = Cell::Value(Value::known(Fixed::from_i64(350_000, FIXED5).unwrap()));
        let page = Page {
            hour: 10,
            ask: Ask { offset: 0, limit: 10, filter: None, sift: Default::default() },
            total: 1,
            bounded: false,
            gaps: Vec::new(),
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
                            known("Sea zone 42"),
                            Cell::Int(1),
                            Cell::Int(2),
                            two,
                            one.clone(),
                            zero.clone(),
                            zero.clone(),
                            zero.clone(),
                            one,
                            zero.clone(),
                            zero.clone(),
                            zero,
                            ic,
                            known(STATUS_ONGOING),
                            Cell::Empty,
                            Cell::Key(RowKey::new("combat:77:2")),
                        ],
                        children: Vec::new(),
                    },
                ),
            }],
        };
        let sides = [Side::Read(holders())];
        let beside = Beside::new(NAVAL_BATTLES.beside(), &sides);
        let options = NAVAL_BATTLES.options([]).unwrap();
        let model = battles_table(&options, &page, &beside, 10).unwrap();
        assert_eq!(model.rows().len(), 1);
        assert_eq!(model.spec().end_note.as_deref(), Some("1 Battle"));
        let countries_col = model.column("countries").unwrap();
        let flags_text = widget_models::table::exact_text(&model, 0, countries_col);
        assert!(flags_text.contains("Aldenmark") && flags_text.contains("Bexholm"), "{flags_text}");
        assert!(model.column("kind").is_none(), "no column of one identical battle icon");
        let result_col = model.column("result").unwrap();
        assert!(!model.look(result_col).hideable, "the result is the last column to give up its room");
        assert!(model.rows().info(0).tips.is_empty(), "the hover adds nothing the pair columns and sides already say when neither side had convoys");
        let convoys = convoy_tips(SIDES[1], &Cell::Value(Value::known(Fixed::integer(3))), &Cell::Value(Value::Zero));
        let labels: Vec<&str> = convoys.iter().map(|line| &*line.label).collect();
        assert_eq!(labels, ["Convoys (Def)", "Convoys Sunk (Def)"], "a side's convoys, which the ship counts fold in, are told apart");
        let detail = model.rows().info(0).detail.clone().expect("a battle row opens the battle window");
        assert_eq!((&*detail.detail, &*detail.subject), (DETAIL, "combat:77:2@2.0"));

        let opts_filter = NAVAL_BATTLES.options([(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from("KQB#2"))))]).unwrap();
        assert_eq!(filter(&opts_filter), Some(Filter::one(COL_COUNTRY as u8, 2)));

        let mut won = page;
        if let Some(row) = won.rows.first_mut() {
            row.occurrence.cells[COL_RESULT] = known(STATUS_ATTACKER_WON);
        }
        let tone = |options: &Options| match battles_table(options, &won, &beside, 10).unwrap().rows().cell(0, result_col) {
            widget_models::table::TableCell::Status(status) => (status.word.text().map(|w| w.as_str().to_owned()), status.mark, status.tone),
            other => panic!("a result is a status: {other:?}"),
        };
        let chosen = |tag: &str| NAVAL_BATTLES.options([(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
        let word = |w: &str| Some(w.to_owned());
        assert_eq!(tone(&chosen("KQA#1")), (word(WON), StatusMark::Won, Tone::Positive), "the chosen country led the winning side");
        assert_eq!(tone(&chosen("KQB#2")), (word(LOST), StatusMark::Lost, Tone::Negative), "the chosen country led the losing side");
        assert_eq!(tone(&options), (word(STATUS_ATTACKER_WON), StatusMark::Fill, Tone::Plain), "with no country chosen a result names the winning side");
        let pairs = battles_table(&options, &won, &beside, 10).unwrap();
        let sunk = pairs.column("ships_sunk").unwrap();
        assert!(matches!(pairs.rows().cell(0, sunk), widget_models::table::TableCell::Pair(pair) if pair.split.is_empty()), "a pair of counts draws no split line under its figures");
        let mut convoys = won;
        if let Some(row) = convoys.rows.first_mut() {
            row.occurrence.cells[COL_DEFENDER_CONVOYS] = Cell::Value(Value::known(Fixed::integer(5)));
            row.occurrence.cells[COL_DEFENDER_CONVOYS_SUNK] = Cell::Value(Value::known(Fixed::integer(2)));
        }
        let with_convoys = battles_table(&options, &convoys, &beside, 10).unwrap();
        let pair = |key: &str| match with_convoys.rows().cell(0, with_convoys.column(key).unwrap()) {
            widget_models::table::TableCell::Pair(pair) => (pair.a.clone(), pair.b.clone()),
            other => panic!("{key} is a pair: {other:?}"),
        };
        assert_eq!(pair("ships_sunk"), (Value::known(Fixed::ZERO), Value::known(Fixed::integer(1))), "ships sunk counts ships, never the convoys sunk beside them");
        assert_eq!(pair("ships"), (Value::known(Fixed::integer(2)), Value::known(Fixed::integer(1))), "ships counts ships, never convoys");
        let card: Vec<&str> = with_convoys.rows().info(0).tips.iter().map(|line| &*line.label).collect();
        assert_eq!(card, ["Convoys (Def)", "Convoys Sunk (Def)"], "the convoys are told in the card");
    }
}
