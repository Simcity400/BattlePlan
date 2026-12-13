use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Bound, Format, Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::battles_log::{self, BATTLES_LOG};

const READS: &[Read] = &[Read { dataset: &BATTLES_LOG, params: &[] }, HOLDERS];

pub const EMPTY: &str = "No Matching Battles";
pub const DETAIL: &str = "battle:land";
const MISSING_CELL: &str = "The battle log holds no reading here";

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&BATTLES_LOG, "country", options, CHOSEN.name)
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(v) => v.clone(),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        _ => Value::NotRecorded(reason(MISSING_CELL)),
    }
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(t) => t.clone(),
        _ => TextValue::NotRecorded(reason(MISSING_CELL)),
    }
}

fn side_flags(labels: &Labels, cell: &Cell, hour: i32) -> Vec<Who> {
    let Cell::Text(tv) = cell else { return Vec::new() };
    let Some(raw) = tv.text() else { return Vec::new() };
    raw.as_str()
        .split(',')
        .filter_map(|part| part.parse::<u64>().ok())
        .map(|slot| {
            let (name, paint, art) = labels.who_at(slot, hour);
            let who = Who::new(name);
            let who = match paint {
                Some(paint) => who.paint(paint),
                None => who,
            };
            match art {
                Some(art) => who.art(art),
                None => who,
            }
        })
        .collect()
}

pub const BATTLE_OF: &str = "Battle of";

pub fn ordinal(number: u64) -> String {
    let suffix = match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

pub fn battle_title(place: &TextValue, number: &Cell) -> TextValue {
    let Some(name) = place.text() else { return place.clone() };
    let Some(number) = number.value().and_then(Value::measured).and_then(|n| u64::try_from(n.trunc()).ok()).filter(|&n| n > 0) else {
        return place.clone();
    };
    let title = match number {
        1 => format!("{BATTLE_OF} {}", name.as_str()),
        n => format!("{} {BATTLE_OF} {}", ordinal(n), name.as_str()),
    };
    match (Text::new(title), place) {
        (Ok(text), TextValue::Partial { reason, bound, .. }) => TextValue::Partial { text, reason: reason.clone(), bound: *bound },
        (Ok(text), _) => TextValue::Known(text),
        (Err(_), _) => place.clone(),
    }
}

pub const ATTACKERS: &str = "Attackers";
pub const DEFENDERS: &str = "Defenders";
pub const DIVISIONS: &str = "Divisions";
pub const AT_START: &str = "At The Battle's Start";
const NO_NAME: &str = "Country not recorded";

fn participants(labels: &Labels, cell: &Cell, hour: i32) -> TextValue {
    let Cell::Text(side) = cell else { return TextValue::NotRecorded(reason(MISSING_CELL)) };
    let Some(raw) = side.text() else { return side.clone() };
    let mut names: Vec<String> = Vec::new();
    let mut why: Option<widget_data::Reason> = match side {
        TextValue::Partial { reason, .. } => Some(reason.clone()),
        _ => None,
    };
    for slot in raw.as_str().split(',').filter_map(|part| part.parse::<u64>().ok()) {
        match labels.who_at(slot, hour).0 {
            TextValue::Known(name) => names.push(name.as_str().to_owned()),
            TextValue::Partial { text, reason, .. } => {
                names.push(text.as_str().to_owned());
                why.get_or_insert(reason);
            }
            TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => {
                why.get_or_insert(reason);
            }
        }
    }
    match (Text::new(names.join(", ")), why) {
        (Ok(text), None) => TextValue::Known(text),
        (Ok(text), Some(reason)) => TextValue::Partial { text, reason, bound: Bound::Partial },
        (Err(_), why) => TextValue::NotRecorded(why.unwrap_or_else(|| reason(NO_NAME))),
    }
}

fn tips(labels: &Labels, cells: &[Cell], hour: i32) -> Vec<TipLine> {
    let mut tips = vec![
        TipLine::text(ATTACKERS, participants(labels, &cells[battles_log::ATTACKERS], hour)).divider(),
        TipLine::text(DEFENDERS, participants(labels, &cells[battles_log::DEFENDERS], hour)),
    ];
    if cells.get(battles_log::DIVISIONS_AT).and_then(Cell::text).and_then(TextValue::text).is_some() {
        tips.push(TipLine::text(DIVISIONS, TextValue::Known(Text::new(AT_START).expect("a label"))));
    }
    tips
}

fn fought_on(cell: &Cell, chosen: &Filter) -> bool {
    text(cell).text().is_some_and(|slots| slots.as_str().split(',').filter_map(|slot| slot.parse::<u64>().ok()).any(|slot| chosen.contains(slot)))
}

fn status(cells: &[Cell], chosen: Option<&Filter>) -> (Status, bool) {
    let word = text(&cells[battles_log::RESULT]);
    let live = word.text().is_some_and(|t| t.as_str() == battles_log::ONGOING);
    let side = |at: usize| chosen.is_some_and(|chosen| fought_on(&cells[at], chosen));
    let outcome = |won: bool| if won { Tone::Positive } else { Tone::Negative };
    let (mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(battles_log::ONGOING) => (StatusMark::Dot, Tone::Accent),
        Some(won @ (battles_log::ATTACKER_WON | battles_log::DEFENDER_WON)) => match (side(battles_log::ATTACKERS), side(battles_log::DEFENDERS)) {
            (true, false) => (StatusMark::Fill, outcome(won == battles_log::ATTACKER_WON)),
            (false, true) => (StatusMark::Fill, outcome(won == battles_log::DEFENDER_WON)),
            _ => (StatusMark::Fill, Tone::Plain),
        },
        _ => (StatusMark::Outline, Tone::Grey),
    };
    (Status { word, mark, tone }, live)
}

pub fn battles_log_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let chosen = filter(options);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let battle = t.who("battle", "Battle").id();
    let province = t.text("province", "Province").id();
    let sides = t.flags("sides", "Sides").id();
    let casualties = t.pair("casualties", "Casualties", Format::Integer, ("Attacker", "Defender")).id();
    let ic = t.pair("ic", "IC Lost", Format::Decimal1, ("Attacker", "Defender")).id();
    let divisions = t.pair("divisions", "Divisions", Format::Integer, ("Attacker", "Defender")).id();
    let result = t.status("result", "Result").keep().id();
    t.title(BATTLES_LOG.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = match cells[battles_log::DATE] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
            _ => o.born,
        };
        let mut flags = side_flags(&labels, &cells[battles_log::ATTACKERS], o.born);
        flags.extend(side_flags(&labels, &cells[battles_log::DEFENDERS], o.born));
        let (st, live) = status(cells, chosen.as_ref());
        let item = Who::new(battle_title(&text(&cells[battles_log::PLACE]), &cells[battles_log::NUMBER]));
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .who(battle, item)
            .text(province, text(&cells[battles_log::PROVINCE]))
            .flags(sides, flags)
            .pair(casualties, value(&cells[battles_log::ATTACKER_CASUALTIES]), value(&cells[battles_log::DEFENDER_CASUALTIES]), Vec::new())
            .pair(ic, value(&cells[battles_log::ATTACKER_IC]), value(&cells[battles_log::DEFENDER_IC]), Vec::new())
            .pair(divisions, value(&cells[battles_log::ATTACKER_DIVISIONS]), value(&cells[battles_log::DEFENDER_DIVISIONS]), Vec::new())
            .status(result, st)
            .tips(tips(&labels, cells, o.born));
        let r = match battles_log::battle_key(o) {
            Some(battle) => r.detail(DETAIL, "Land Battle", &format!("{}@{}.{}", battle.encode(), o.born, o.id)),
            None => r,
        };
        if live {
            r.live();
        }
    }
    t.counted(page.total, "Land Battle", "Land Battles");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("{name} has fought no land battle"), "No land battle has been fought");
        t.empty(EMPTY, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "land-battles",
    view: "default",
    title: "Land Battles",
    group: "Army",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: &[CHOSEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: battles_log_table, filter })),
};
