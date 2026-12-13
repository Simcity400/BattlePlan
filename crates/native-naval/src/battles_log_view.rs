use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};
use widget_models::table::{Segment, Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::battles_log::{
    BATTLES_LOG, COL_ATTACKER, COL_ATTACKER_CONVOYS, COL_ATTACKER_CONVOYS_SUNK, COL_ATTACKER_IC, COL_ATTACKER_SHIPS, COL_ATTACKER_SUNK, COL_BATTLE, COL_DATE, COL_DEFENDER,
    COL_DEFENDER_CONVOYS, COL_DEFENDER_CONVOYS_SUNK, COL_DEFENDER_IC, COL_DEFENDER_SHIPS, COL_DEFENDER_SUNK, COL_RESULT, KEY_COUNTRY, STATUS_ATTACKER_WON, STATUS_DEFENDER_WON,
    STATUS_ONGOING,
};

pub const DETAIL: &str = "battle:naval";

const READS: &[Read] = &[Read { dataset: &BATTLES_LOG, params: &[] }, HOLDERS];

pub const EMPTY: &str = "No Matching Battles";
pub const SIDES: [&str; 2] = ["Attacker", "Defender"];

struct SideCells<'a> {
    ships: &'a Cell,
    convoys: &'a Cell,
    sunk: &'a Cell,
    convoys_sunk: &'a Cell,
    ic: &'a Cell,
}

fn none(value: &Value) -> bool {
    matches!(value, Value::Zero) || value.measured().is_some_and(|v| v == Fixed::ZERO)
}

fn side_tips(label: &str, who: Option<TextValue>, side: &SideCells<'_>) -> Vec<TipLine> {
    let (convoys, convoys_sunk) = (value(side.convoys), value(side.convoys_sunk));
    let show_convoys = !(none(&convoys) && none(&convoys_sunk));
    let mut out = vec![
        TipLine::text(label, who.unwrap_or_else(|| TextValue::NotRecorded(reason(MISSING_CELL)))).divider(),
        TipLine::value("Ships", value(side.ships), Format::Integer).indent(),
    ];
    if show_convoys {
        out.push(TipLine::value("Convoys", convoys, Format::Integer).indent());
    }
    out.push(TipLine::value("Ships Sunk", value(side.sunk), Format::Integer).indent());
    if show_convoys {
        out.push(TipLine::value("Convoys sunk", convoys_sunk, Format::Integer).indent());
    }
    out.push(TipLine::value("IC Lost", value(side.ic), Format::Number(NumberFormat::new(1))).indent());
    out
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

fn sum_vessels(ships: &Cell, convoys: &Cell) -> Value {
    let s = value(ships);
    let c = value(convoys);
    match (s.measured(), c.measured()) {
        (Some(sv), Some(cv)) => match sv.checked_add(cv) {
            Ok(total) => match (&s, &c) {
                (Value::Partial { reason, bound, .. }, _) | (_, Value::Partial { reason, bound, .. }) => Value::partial(total, reason.clone(), *bound),
                _ => Value::known(total),
            },
            Err(_) => Value::NotRecorded(reason(MISSING_CELL)),
        },
        _ => {
            let why = s.reason().or_else(|| c.reason()).cloned().unwrap_or_else(|| reason(MISSING_CELL));
            Value::NotRecorded(why)
        }
    }
}

fn who_at(labels: &Labels, cell: &Cell, at_hour: i32) -> (Option<Who>, Option<Paint>) {
    match cell {
        Cell::Int(slot) => match u64::try_from(*slot).ok() {
            Some(slot) => {
                let (name, paint, art) = labels.who_at(slot, at_hour);
                let clean_paint = match paint {
                    Some(Paint::Role(_)) | None => None,
                    Some(other) => Some(other),
                };
                let who = Who::new(name);
                let who = match clean_paint {
                    Some(p) => who.paint(p),
                    None => who,
                };
                let who = match art {
                    Some(a) => who.art(a),
                    None => who,
                };
                (Some(who), clean_paint)
            }
            None => (None, None),
        },
        Cell::Text(text) => (Some(Who::new(text.clone())), None),
        _ => (None, None),
    }
}

fn split_bar(a: &Value, b: &Value, paints: [Option<Paint>; 2]) -> Vec<Segment> {
    let (Some(av), Some(bv)) = (a.measured(), b.measured()) else {
        return Vec::new();
    };
    if av.is_negative() || bv.is_negative() {
        return Vec::new();
    }
    let Ok(total) = av.checked_add(bv) else {
        return Vec::new();
    };
    if total.is_zero() {
        return Vec::new();
    }
    let total_f = total.approx_f64();
    if total_f <= 0.0 {
        return Vec::new();
    }
    let share_a = ((av.approx_f64() / total_f) * 10_000.0).round() as i64;
    let share_a = share_a.clamp(0, 10_000);
    let share_b = 10_000 - share_a;
    let mut out = Vec::with_capacity(2);
    if share_a > 0
        && let Ok(f) = Fixed::from_i64(share_a, 4)
    {
        out.push(Segment { share: f, paint: paints[0].unwrap_or(Paint::Series(0)), hatched: paints[0].is_none() });
    }
    if share_b > 0
        && let Ok(f) = Fixed::from_i64(share_b, 4)
    {
        out.push(Segment { share: f, paint: paints[1].unwrap_or(Paint::Series(1)), hatched: paints[1].is_none() });
    }
    out
}

fn led_by(cell: &Cell, chosen: &Filter) -> bool {
    matches!(cell, Cell::Int(slot) if u64::try_from(*slot).is_ok_and(|slot| chosen.contains(slot)))
}

fn status_cell(cells: &[Cell], chosen: Option<&Filter>) -> (Status, bool) {
    let word = text(&cells[COL_RESULT]);
    let led = |at: usize| chosen.is_some_and(|chosen| led_by(&cells[at], chosen));
    let outcome = |won: bool| if won { (StatusMark::Won, Tone::Positive) } else { (StatusMark::Lost, Tone::Negative) };
    let (mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(STATUS_ONGOING) => return (Status { word, mark: StatusMark::Half, tone: Tone::Accent }, true),
        Some(won @ (STATUS_ATTACKER_WON | STATUS_DEFENDER_WON)) => match (led(COL_ATTACKER), led(COL_DEFENDER)) {
            (true, false) => outcome(won == STATUS_ATTACKER_WON),
            (false, true) => outcome(won == STATUS_DEFENDER_WON),
            _ => (StatusMark::Fill, Tone::Plain),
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
    let result = t.status("result", "Result").keep().id();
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
        let (atk_who, atk_paint) = who_at(&labels, &cells[COL_ATTACKER], battle_hour);
        let (def_who, def_paint) = who_at(&labels, &cells[COL_DEFENDER], battle_hour);
        let names = [atk_who.as_ref().map(|w| w.name.clone()), def_who.as_ref().map(|w| w.name.clone())];
        let mut flags = Vec::with_capacity(2);
        flags.extend(atk_who);
        flags.extend(def_who);
        let paints = [atk_paint, def_paint];
        let [atk_name, def_name] = names;
        let mut tips = side_tips(
            SIDES[0],
            atk_name,
            &SideCells { ships: &cells[COL_ATTACKER_SHIPS], convoys: &cells[COL_ATTACKER_CONVOYS], sunk: &cells[COL_ATTACKER_SUNK], convoys_sunk: &cells[COL_ATTACKER_CONVOYS_SUNK], ic: &cells[COL_ATTACKER_IC] },
        );
        tips.extend(side_tips(
            SIDES[1],
            def_name,
            &SideCells { ships: &cells[COL_DEFENDER_SHIPS], convoys: &cells[COL_DEFENDER_CONVOYS], sunk: &cells[COL_DEFENDER_SUNK], convoys_sunk: &cells[COL_DEFENDER_CONVOYS_SUNK], ic: &cells[COL_DEFENDER_IC] },
        ));

        let atk_sunk = sum_vessels(&cells[COL_ATTACKER_SUNK], &cells[COL_ATTACKER_CONVOYS_SUNK]);
        let def_sunk = sum_vessels(&cells[COL_DEFENDER_SUNK], &cells[COL_DEFENDER_CONVOYS_SUNK]);
        let sunk_split = split_bar(&atk_sunk, &def_sunk, paints);

        let atk_ic = value(&cells[COL_ATTACKER_IC]);
        let def_ic = value(&cells[COL_DEFENDER_IC]);
        let ic_split = split_bar(&atk_ic, &def_ic, paints);

        let atk_ships = sum_vessels(&cells[COL_ATTACKER_SHIPS], &cells[COL_ATTACKER_CONVOYS]);
        let def_ships = sum_vessels(&cells[COL_DEFENDER_SHIPS], &cells[COL_DEFENDER_CONVOYS]);

        let (status, is_live) = status_cell(cells, chosen.as_ref());
        let r = t
            .row(&key)
            .hour(battle_hour)
            .at(date, battle_hour)
            .flags(countries, flags)
            .text(battle, text(&cells[COL_BATTLE]))
            .pair(ships_sunk, atk_sunk, def_sunk, sunk_split)
            .pair(ic_lost, atk_ic, def_ic, ic_split)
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
        let why = views::log::none(options, COUNTRY.name, beside, page, |name| format!("No ship of {name} has fought a naval battle"), "No naval battle has been fought");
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
    options: &[COUNTRY],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: battles_table, filter })),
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
            ask: Ask { offset: 0, limit: 10, filter: None },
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
        let tips = &model.rows().info(0).tips;
        let labels: Vec<&str> = tips.iter().map(|line| &*line.label).collect();
        assert_eq!(labels, ["Attacker", "Ships", "Ships Sunk", "IC Lost", "Defender", "Ships", "Ships Sunk", "IC Lost"], "each side's readings, convoys left out where a side had none");
        assert!(matches!(&tips[0].figure, widget_models::table::TipFigure::Text(TextValue::Known(name)) if name.as_str() == "Aldenmark"));
        assert_eq!(tips[1].figure, widget_models::table::TipFigure::Value(Value::known(Fixed::integer(2)), Format::Integer));
        assert_eq!(tips[6].figure, widget_models::table::TipFigure::Value(Value::known(Fixed::integer(1)), Format::Integer));
        let detail = model.rows().info(0).detail.clone().expect("a battle row opens the battle window");
        assert_eq!((&*detail.detail, &*detail.subject), (DETAIL, "combat:77:2@2.0"));

        let opts_filter = NAVAL_BATTLES.options([(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from("KQB#2"))))]).unwrap();
        assert_eq!(filter(&opts_filter), Some(Filter::one(COL_COUNTRY as u8, 2)));

        let mut won = page;
        if let Some(row) = won.rows.first_mut() {
            row.occurrence.cells[COL_RESULT] = known(STATUS_ATTACKER_WON);
        }
        let tone = |options: &Options| match battles_table(options, &won, &beside, 10).unwrap().rows().cell(0, result_col) {
            widget_models::table::TableCell::Status(status) => (status.mark, status.tone),
            other => panic!("a result is a status: {other:?}"),
        };
        let chosen = |tag: &str| NAVAL_BATTLES.options([(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
        assert_eq!(tone(&chosen("KQA#1")), (StatusMark::Won, Tone::Positive), "the chosen country led the winning side");
        assert_eq!(tone(&chosen("KQB#2")), (StatusMark::Lost, Tone::Negative), "the chosen country led the losing side");
        assert_eq!(tone(&options), (StatusMark::Fill, Tone::Plain), "with no country chosen a result is neither");
    }
}
