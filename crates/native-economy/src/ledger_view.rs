use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::log::{Child, Filter, Occurrence};
use dataset::log_read::Page;
use dataset::log_sift::{Keep, Sift, Vacant, Word};
use dataset::rows::reason;
use views::common::COUNTRIES as CHOSEN;
use views::log::{LogProgram, REVERSED, SEARCH, Sort};
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::date::format_date_time;
use widget_data::model::{Cell, Valid};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_models::table::{Figure, Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::ledger::{self, LEDGER};
use crate::market::FIXED5;

const READS: &[Read] = &[Read { dataset: &LEDGER, params: &[] }, LABELS];

pub const EMPTY: &str = "No Matching Market Contracts";
pub const EMPTY_UNFILTERED: &str = "No Market Contracts";
const NOT_A_FIGURE: &str = "Not recorded at this hour";

pub const OPEN_REQUESTS: OptionSpec = OptionSpec { name: "requests", label: "Include Open Requests", kind: OptionKind::Toggle { default: true } };
pub const ENDED: OptionSpec = OptionSpec { name: "ended", label: "Include Ended Contracts", kind: OptionKind::Toggle { default: true } };
pub const ORDER: OptionSpec = OptionSpec {
    name: views::log::ORDER,
    label: "Sort By",
    kind: OptionKind::Choice { choices: &[(views::log::DATE, "Date"), ("country", "Country"), ("equipment", "Equipment"), ("delivered", "Delivered"), ("paid", "Paid"), ("status", "Status")], default: views::log::DATE },
};

const SORTS: &[Sort] = &[
    Sort { choice: views::log::DATE, shown: "date", stored: ledger::DATE, descending: true, countries: false },
    Sort { choice: "country", shown: "parties", stored: ledger::SELLER, descending: false, countries: true },
    Sort { choice: "equipment", shown: "equipment", stored: ledger::EQUIPMENT, descending: false, countries: false },
    Sort { choice: "delivered", shown: "delivered", stored: ledger::DELIVERED, descending: true, countries: false },
    Sort { choice: "paid", shown: "paid", stored: ledger::PAID, descending: true, countries: false },
    Sort { choice: "status", shown: "status", stored: ledger::STATUS, descending: false, countries: false },
];

fn filter(options: &Options) -> Option<Filter> {
    views::log::countries(&LEDGER, "country", options, CHOSEN.name)
}

fn sift(options: &Options, beside: &Beside<'_>) -> Sift {
    let mut sift = views::log::searched(options, beside);
    let (requests, ended) = (options.toggle(OPEN_REQUESTS.name), options.toggle(ENDED.name));
    if !(requests && ended) {
        let mut words = vec![Word::Text(Arc::from(ledger::CONTRACT_STARTED)), Word::Text(Arc::from(ledger::UNAVAILABLE)), Word::NotRecorded];
        if requests {
            words.push(Word::Text(Arc::from(ledger::REQUEST_POSTED)));
        }
        if ended {
            words.extend([Word::Text(Arc::from(ledger::CONTRACT_ENDED)), Word::Text(Arc::from(ledger::REQUEST_ENDED))]);
        }
        sift.keep.extend(u8::try_from(ledger::STATUS).ok().map(|column| Keep::new(column, words)));
    }
    sift.order = views::log::ordered(SORTS, options, beside).map(|order| {
        let order = if order.column == ledger::PAID as u8 || order.column == ledger::DELIVERED as u8 { order.vacant(Vacant::Zero) } else { order };
        match chosen_slots(options, beside) {
            slots if order.column == ledger::PAID as u8 && !slots.is_empty() => order.signed(ledger::BUYER as u8, ledger::SELLER as u8, slots),
            _ => order,
        }
    });
    sift
}

fn chosen_slots(options: &Options, beside: &Beside<'_>) -> Vec<i64> {
    let labels = Labels::of(beside);
    options
        .countries(CHOSEN.name)
        .iter()
        .flat_map(|tag| match tag.rsplit_once('#').and_then(|(_, slot)| slot.parse::<u64>().ok()) {
            Some(slot) => vec![slot],
            None => labels.slots(tag),
        })
        .filter_map(|slot| i64::try_from(slot).ok())
        .collect()
}

fn none_yet(value: Value) -> Value {
    match value {
        Value::NotApplicable(_) => Value::Zero,
        other => other,
    }
}

fn paid_on(cells: &[Cell], paid: Value) -> Value {
    let request = matches!(written(&cells[ledger::STATUS]), Some(ledger::REQUEST_POSTED | ledger::REQUEST_ENDED));
    if request { paid } else { none_yet(paid) }
}

fn written(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str()),
        _ => None,
    }
}

fn when_text(hour: i32) -> TextValue {
    Text::new(format_date_time(hour)).map_or_else(|_| TextValue::NotApplicable(reason(NOT_A_FIGURE)), TextValue::Known)
}

pub const SHOWN_EVENTS: u16 = 32;
pub const SHOW_FEWER: &str = "Show Fewer Events";

fn is_terms(child: &Child) -> bool {
    written(&child.cells[ledger::STATUS]) == Some(ledger::TERMS)
}

fn delivered_of(o: &Occurrence, terms: &Child) -> Value {
    let design = &terms.cells[ledger::DESIGN];
    let latest = o.children.iter().rev().find(|child| !is_terms(child) && !matches!(design, Cell::Empty) && child.cells.get(ledger::DESIGN) == Some(design));
    match latest.and_then(|child| child.cells.get(ledger::DESIGN_DELIVERED)) {
        Some(Cell::Value(Value::Partial { value, .. })) => Value::known(*value),
        Some(Cell::Value(value)) => value.clone(),
        _ => Value::Zero,
    }
}

fn item_name(child: &Child) -> String {
    written(&child.cells[ledger::EQUIPMENT]).map_or_else(|| ledger::NO_DESIGN.to_owned(), str::to_owned)
}

fn lifecycle(o: &Occurrence, hour: i32) -> Vec<TipLine> {
    let first = |word: &str| o.children.iter().find(|child| written(&child.cells[ledger::STATUS]) == Some(word)).map(|child| child.hour);
    let amount = Format::Number(NumberFormat::new(FIXED5));
    let mut tips = Vec::new();
    if let Some(id) = value(&o.cells[ledger::CONTRACT_ID]).exact() {
        tips.push(TipLine::text("Contract ID", Text::new(id.to_string()).map_or_else(|_| TextValue::NotApplicable(reason(NOT_A_FIGURE)), TextValue::Known)));
    }
    tips.push(TipLine::text("Totals At", when_text(hour)));
    if let Some(events) = value(&o.cells[ledger::EVENTS]).exact() {
        tips.push(TipLine::value("Events In Range", Value::known(events), Format::Integer));
    }
    if first(ledger::REQUEST_POSTED).is_none() && first(ledger::CONTRACT_STARTED).is_none() {
        tips.push(TipLine::text("First Seen", when_text(started(o))));
    }
    for (label, words) in [("Requested", &[ledger::REQUEST_POSTED][..]), ("Started", &[ledger::CONTRACT_STARTED][..]), ("Ended", &[ledger::CONTRACT_ENDED, ledger::REQUEST_ENDED][..])] {
        if let Some(hour) = words.iter().find_map(|word| first(word)) {
            tips.push(TipLine::text(label, when_text(hour)));
        }
    }
    let items: Vec<&Child> = o.children.iter().filter(|child| is_terms(child)).collect();
    let price = Format::Number(NumberFormat::new(FIXED5).unit("CIC"));
    if let [item] = items.as_slice() {
        tips.push(TipLine::value("Price", value(&item.cells[ledger::PRICE]), price));
    } else if !items.is_empty() {
        let names: Vec<String> = items.iter().map(|item| item_name(item)).collect();
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        for (item, name) in items.iter().zip(&names) {
            let repeated = names.iter().filter(|other| *other == name).count() > 1;
            let nth = seen.entry(name.as_str()).and_modify(|n| *n += 1).or_insert(1);
            let label = if repeated { format!("{name} ({nth})") } else { name.clone() };
            let mut line = format!("{} / {}", widget_data::fact::printed(&delivered_of(o, item), &amount).drawn, widget_data::fact::printed(&value(&item.cells[ledger::CONTRACTED]), &amount).drawn);
            let agreed = value(&item.cells[ledger::PRICE]);
            if agreed.measured().is_some() {
                line = format!("{line} \u{b7} {}", widget_data::fact::printed(&agreed, &price).drawn);
            }
            tips.push(TipLine::text(label, Text::new(line).map_or_else(|_| TextValue::NotApplicable(reason(NOT_A_FIGURE)), TextValue::Known)));
        }
        return tips;
    }
    let mut designs: BTreeMap<String, Value> = BTreeMap::new();
    for child in o.children.iter().filter(|child| written(&child.cells[ledger::STATUS]) == Some(ledger::DELIVERY)) {
        let Some(name) = written(&child.cells[ledger::EQUIPMENT]) else { continue };
        let amount = value(&child.cells[ledger::DELIVERED]);
        let held = designs.entry(name.to_owned()).or_insert(Value::Zero);
        *held = Value::sum([&*held, &amount]).unwrap_or(amount.clone());
    }
    if designs.len() > 1 {
        tips.extend(designs.into_iter().map(|(name, delivered)| TipLine::value(name, delivered, amount.clone())));
    }
    tips
}

fn started(o: &Occurrence) -> i32 {
    match o.cells[ledger::DATE] {
        Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
        _ => o.born,
    }
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(Value::Partial { value, .. }) => Value::known(*value),
        Cell::Value(value) => value.clone(),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        _ => Value::NotApplicable(reason(NOT_A_FIGURE)),
    }
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        _ => TextValue::NotRecorded(reason(NOT_A_FIGURE)),
    }
}

fn who(labels: &Labels, cell: &Cell) -> Option<Who> {
    match cell {
        Cell::Int(slot) => {
            let (name, paint, art) = labels.who(u64::try_from(*slot).ok()?);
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

fn status(cell: &Cell) -> Status {
    let word = text(cell);
    let (mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(ledger::CONTRACT_STARTED) => (StatusMark::Half, Tone::Positive),
        Some(ledger::REQUEST_POSTED) => (StatusMark::Outline, Tone::Accent),
        Some(ledger::DELIVERY | ledger::PAYMENT) => (StatusMark::Fill, Tone::Plain),
        Some(ledger::CONTRACT_ENDED | ledger::REQUEST_ENDED) => (StatusMark::Dash, Tone::Grey),
        _ => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

fn signed(paid: Value, buyer: bool) -> Value {
    if !buyer {
        return paid;
    }
    match paid {
        Value::Known(n) => Fixed::ZERO.checked_sub(n.get()).map_or(Value::Known(n), Value::known),
        Value::Partial { value, reason, bound } => match Fixed::ZERO.checked_sub(value).ok() {
            Some(negated) => Value::Partial { value: negated, reason, bound: if bound == Bound::AtLeast { Bound::Partial } else { bound } },
            None => Value::Partial { value, reason, bound },
        },
        other => other,
    }
}

pub(crate) fn equipment_who(cells: &[Cell]) -> Who {
    let name = text(&cells[ledger::EQUIPMENT]);
    match &cells[ledger::ART] {
        Cell::Art(art) => Who::new(name).art(art.clone()),
        _ => Who::new(name),
    }
}

pub fn ledger_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let chosen = filter(options);
    let amount = Format::Number(NumberFormat::new(FIXED5));
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").keep().id();
    let equipment = t.who("equipment", "Equipment").keep().id();
    let parties = t.flags("parties", "Seller And Buyer").led().id();
    let delivered = t.figure("delivered", "Delivered", amount.clone()).inapplicable("").id();
    let paid = t.figure("paid", "Paid", amount).unit("CIC").inapplicable("").id();
    let state = t.status("status", "Status").keep().id();
    t.title(LEDGER.title);
    views::log::stored(&mut t, SORTS, options);
    views::log::gaps(&mut t, page);
    let deal = |hour: i32, o: &Occurrence| (hour, o.cells[ledger::SELLER].clone(), o.cells[ledger::BUYER].clone());
    let contracts: Vec<((i32, Cell, Cell), &[Cell])> = page.rows.iter().map(|row| &row.occurrence).filter(|o| matches!(written(&o.cells[ledger::STATUS]), Some(ledger::CONTRACT_STARTED | ledger::CONTRACT_ENDED)) && written(&o.cells[ledger::EQUIPMENT]).is_some()).map(|o| (deal(started(o), o), o.cells.as_slice())).collect();
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let accepted = (written(&o.cells[ledger::EQUIPMENT]).is_none() && matches!(written(&o.cells[ledger::STATUS]), Some(ledger::REQUEST_ENDED)))
            .then(|| { let held = deal(o.born, o); contracts.iter().find(|(terms, _)| *terms == held).map(|(_, cells)| *cells) })
            .flatten();
        let terms: Vec<Cell> = match accepted {
            Some(contract) => o.cells.iter().enumerate().map(|(at, cell)| if matches!(at, ledger::EQUIPMENT | ledger::ART | ledger::CONTRACTED) { contract[at].clone() } else { cell.clone() }).collect(),
            None => o.cells.clone(),
        };
        let cells = &terms;
        let when = |cell: &Cell| match cell {
            Cell::Int(at) => i32::try_from(*at).unwrap_or(o.born),
            _ => o.born,
        };
        let buyer_chosen = chosen.as_ref().is_some_and(|f| matches!(cells[ledger::BUYER], Cell::Int(at) if u64::try_from(at).ok().is_some_and(|slot| f.contains(slot))));
        let seller_chosen = chosen.as_ref().is_some_and(|f| matches!(cells[ledger::SELLER], Cell::Int(at) if u64::try_from(at).ok().is_some_and(|slot| f.contains(slot))));
        let bought = buyer_chosen && !seller_chosen;
        let mut party = vec![];
        party.extend(who(&labels, &cells[ledger::SELLER]));
        party.extend(who(&labels, &cells[ledger::BUYER]));
        let item = equipment_who(cells);
        let r = t
            .row(&key)
            .hour(when(&cells[ledger::DATE]))
            .at(date, when(&cells[ledger::DATE]))
            .who(equipment, item)
            .flags(parties, party)
            .figure(delivered, Figure::of(none_yet(value(&cells[ledger::DELIVERED]))).out_of(value(&cells[ledger::CONTRACTED])))
            .figure(paid, Figure::of(paid_on(cells, signed(value(&cells[ledger::PAID]), bought))))
            .status(state, status(&cells[ledger::STATUS]))
            .tips(lifecycle(o, page.hour));
        let events: Vec<&Child> = o.children.iter().filter(|child| !is_terms(child)).collect();
        if !events.is_empty() {
            r.branch();
        }
        if events.len() > usize::from(SHOWN_EVENTS) {
            let newest = events.iter().map(|child| child.hour).max().unwrap_or(o.born);
            let blank = || Value::NotApplicable(reason(NOT_A_FIGURE));
            for (fold, name) in [("all", format!("Show All {} Events", events.len())), ("fewer", SHOW_FEWER.to_owned())] {
                let row = t
                    .row(&format!("{key}/{fold}"))
                    .parent(&key)
                    .hour(newest)
                    .date(date, blank())
                    .who(equipment, Who::new(Text::new(name).map_or_else(|_| TextValue::NotApplicable(reason(NOT_A_FIGURE)), TextValue::Known)))
                    .flags(parties, Vec::new())
                    .figure(delivered, Figure::of(blank()))
                    .figure(paid, Figure::of(blank()))
                    .status(state, Status { word: TextValue::NotApplicable(reason(NOT_A_FIGURE)), mark: StatusMark::Outline, tone: Tone::Grey })
                    .muted();
                if fold == "all" { row.shows_more(SHOWN_EVENTS) } else { row.shows_fewer() };
            }
        }
        for (n, child) in events.into_iter().enumerate() {
            let cells = &child.cells;
            let item = equipment_who(cells);
            t.row(&format!("{key}/{n}"))
                .parent(&key)
                .hour(child.hour)
                .at(date, child.hour)
                .who(equipment, item)
                .flags(parties, Vec::new())
                .figure(delivered, Figure::of(value(&cells[ledger::DELIVERED])))
                .figure(paid, Figure::of(signed(value(&cells[ledger::PAID]), bought)))
                .status(state, status(&cells[ledger::STATUS]));
        }
    }
    t.counted(page.total, "Contract", "Contracts");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty_matching(EMPTY, EMPTY_UNFILTERED);
    }
    t.build().map_err(views::not_built)
}

pub static LEDGER_VIEW: View = View {
    kind: "market-ledger",
    view: "default",
    title: "Market Ledger",
    group: "Economy",
    label: "Ledger",
    family: Family::Table,
    reads: READS,
    options: &[SEARCH, CHOSEN, OPEN_REQUESTS, ENDED, ORDER, REVERSED],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: ledger_table, filter, sift })),
};
