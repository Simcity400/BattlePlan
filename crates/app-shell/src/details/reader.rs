use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit};
use dashboard_engine::{Ask, Generation, Live, Refusal, WindowAsk};
use dataset::log_read::{Page, Row as LogRow};
use dataset::{Descriptor, State};
use native_politics::feed_logs::{CHOICES, DECISIONS, choice, decision};
use views::series::{LABELS, Labels};
use views::{Beside, Side};
use widget_core::format::{FormatOptions, format_text, format_value};
use widget_core::model::{Cell, RowKey, Table};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Reason, TextValue, Value};

use super::Spec;
use super::reading::Handle;

pub const MARKET: &str = native_economy::market::DETAIL;
pub const AIR: &str = native_air::losses_view::DETAIL;
pub const RESERVE: &str = native_wars::occupation_reserve_views::DETAIL;
pub const EVENT: &str = native_politics::feed_log_views::EVENT_DETAIL;
pub const DECISION: &str = native_politics::feed_log_views::DECISION_DETAIL;
pub const ENDPOINTS: [&str; 5] = [MARKET, AIR, RESERVE, EVENT, DECISION];

const SIZE: (f32, f32) = (400.0, 480.0);
const NOWHERE: scene_marks::Rect = scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0);
const fn spec(endpoint: &'static str) -> Spec {
    Spec { endpoint, size: SIZE, fit: Fit::Anchored, pauses: false, facts: false }
}
pub const SPECS: [Spec; 5] = [spec(MARKET), spec(AIR), spec(RESERVE), spec(EVENT), spec(DECISION)];

pub const TERMS_BEYOND_FIRST: &str = "market: every quoted design beyond the first is held in the recorded terms and read by no dataset";
pub const FACTORY_ASSIGNMENT: &str = "market: the factory assignment is held in the recorded terms and read by no dataset";
pub const SUBSIDIES: &str = "market: subsidies are held in the recorded terms and market and read by no dataset";
pub const SUBSIDY_BALANCE: &str = "market: the seller's subsidy balance is held in the recorded market and read by no dataset";
pub const MARKET_ACCESS: &str = "market: automatic market access is held in the recorded market and read by no dataset";
pub const SCOPE: &str = "air: no dataset keeps aircraft losses by region or from a start date";
pub const RAW_ENTRIES: &str = "occupation: the dataset sums each source's entries, so entries in recorded order are not read";
pub const OPTIONS: &str = "event: the event's defined options are read by no dataset";
pub const OFFERED: &str = "event: which options the game offered is not recorded";
pub const EFFECTS: &str = "event: the app does not describe authored effects";
pub const EVENT_KEY: &str = "event: the event's content key is not a column the reader serves";
pub const MISSION_STATE: &str = "decision: mission and failure state are read by no dataset";
pub const PLACE: &str = "decision: the decision's place is not recorded";
pub const DECISION_EFFECTS: &str = "decision: the app does not describe authored effects";
pub const DECISION_KEY: &str = "decision: the decision's content key is not a column the reader serves";
pub const NOT_IN_LOG: &str = "the occurrence is not in the log at this hour";
pub const NO_ROW: &str = "the row is not in the dataset at this hour";
pub const BAD_SUBJECT: &str = "the window's subject does not name a row";
pub const NO_READER: &str = "the recording is not open on a reader";

pub const OTHER_DESIGNS: &str = "Other designs";
pub const FACTORY: &str = "Factory assignment";
pub const SUBSIDIES_LABEL: &str = "Subsidies";
pub const BALANCE_LABEL: &str = "Subsidy balance";
pub const ACCESS_LABEL: &str = "Automatically send market access";
pub const LISTED: &str = "Listed inventory";
pub const PRICE_LEVEL: &str = "Price level";
pub const SCOPE_LABEL: &str = "Region and date range";
pub const RESERVE_HELD: &str = "Reserve manpower held";
pub const NEGATIVE: &str = "Negative entries";
pub const ENTRIES_LABEL: &str = "Entries in recorded order";
pub const COUNTRY: &str = "Country";
pub const FROM: &str = "From";
pub const KIND: &str = "Kind";
pub const FIRED: &str = "Fired";
pub const DESCRIPTION: &str = "Description";
pub const CHOICE: &str = "Choice";
pub const CHOSEN: &str = "Chosen";
pub const OPTIONS_LABEL: &str = "Options";
pub const OFFERED_LABEL: &str = "Offered options";
pub const EFFECTS_LABEL: &str = "Effects";
pub const KEY_LABEL: &str = "Content identity";
pub const TARGET: &str = "Target";
pub const CATEGORY: &str = "Category";
pub const STARTED: &str = "Started";
pub const STATUS: &str = "Status";
pub const TIMER: &str = "Timer";
pub const TIME_LEFT: &str = "Time left";
pub const PP_COST: &str = "PP cost";
pub const CP_COST: &str = "CP cost";
pub const HISTORY: &str = "History";
pub const MISSION_LABEL: &str = "Mission state";
pub const PLACE_LABEL: &str = "Place";

pub fn kind(endpoint: &str) -> Option<&'static str> {
    ENDPOINTS.into_iter().find(|known| *known == endpoint)
}

pub fn hosted(endpoint: &str) -> bool {
    kind(endpoint).is_some() || super::projects::kind(endpoint).is_some() || endpoint == super::factory_parts::DETAIL
}

pub fn title(endpoint: &str) -> Option<&'static str> {
    if super::projects::kind(endpoint).is_some() {
        return super::projects::title(endpoint);
    }
    if endpoint == super::factory_parts::DETAIL {
        return Some(super::factory_parts::TITLE);
    }
    Some(match kind(endpoint)? {
        MARKET => "Market details",
        AIR => "Aircraft loss causes",
        RESERVE => "Occupation reserve",
        EVENT => "Event",
        _ => "Decision",
    })
}

pub fn busy(title: &str, hour: i32) -> Tooltip {
    Tooltip::new(title, Some(hour), vec![TipRow::new("", TipValue::Pending(why("reading")))], NOWHERE)
}

fn why(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn refused(label: &str, name: &str) -> TipRow {
    TipRow::new(label, TipValue::NotApplicable(why(name)))
}

fn heading(label: &str) -> TipRow {
    TipRow::new(label, TipValue::Text(String::new())).strong()
}

fn indented(row: TipRow) -> TipRow {
    TipRow { indent: true, ..row }
}

fn refusal_text(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Gap(gap) => format!("{}: {}", crate::missing::RECORDING_GAP, gap.reason),
        Refusal::Outside { first, last } => format!("outside the recorded hours {first} to {last}"),
        Refusal::Beyond { through } => format!("after the recorded hours through {through}"),
        Refusal::Refused { detail, .. } => detail.to_string(),
        Refusal::Cancelled => "cancelled".to_owned(),
        Refusal::Late => "late".to_owned(),
    }
}

pub trait Source {
    fn tables(&self, descriptors: &[&'static Descriptor], hour: i32) -> Vec<Result<Arc<State>, String>>;
    fn page(&self, descriptor: &'static Descriptor, hour: i32, offset: u64) -> Result<Page, String>;
}

impl Source for Live {
    fn tables(&self, descriptors: &[&'static Descriptor], hour: i32) -> Vec<Result<Arc<State>, String>> {
        let asks: Vec<Ask> = descriptors.iter().map(|descriptor| Ask { instance: descriptor.instance(descriptor.defaults()), at: self.at(hour), sort: None, rows: None }).collect();
        self.answer(&asks, &Generation::new(0)).into_iter().map(|answer| answer.map(|answer| answer.state).map_err(|refusal| refusal_text(&refusal))).collect()
    }

    fn page(&self, descriptor: &'static Descriptor, hour: i32, offset: u64) -> Result<Page, String> {
        let log = views::LogAsk { offset: u32::try_from(offset).unwrap_or(u32::MAX), limit: 1, filter: None };
        let scope = views::Scope { trailing: None, px: 0, zoom: None, log: Some(log) };
        let ask = WindowAsk { instance: descriptor.instance(descriptor.defaults()), at: self.at(hour), scope };
        let answer = self.windows(&[ask], &Generation::new(0)).into_iter().next().ok_or_else(|| NOT_IN_LOG.to_owned())?;
        match answer.map_err(|refusal| refusal_text(&refusal))?.slice.window.base.clone() {
            views::window::Base::Log(page) => Ok(*page),
            _ => Err(NOT_IN_LOG.to_owned()),
        }
    }
}

impl Source for Handle {
    fn tables(&self, descriptors: &[&'static Descriptor], hour: i32) -> Vec<Result<Arc<State>, String>> {
        self.live().tables(descriptors, hour)
    }

    fn page(&self, descriptor: &'static Descriptor, hour: i32, offset: u64) -> Result<Page, String> {
        self.live().page(descriptor, hour, offset)
    }
}

pub fn read(source: &dyn Source, endpoint: &str, subject: &str, hour: i32) -> Tooltip {
    let title = title(endpoint).unwrap_or(endpoint);
    let made = match kind(endpoint) {
        Some(MARKET) => market(source, subject, hour),
        Some(AIR) => air(source, subject, hour),
        Some(RESERVE) => reserve(source, subject, hour),
        Some(EVENT) => event(source, subject, hour),
        Some(DECISION) => decision_window(source, subject, hour),
        _ => Err(BAD_SUBJECT.to_owned()),
    };
    made.unwrap_or_else(|why_not| missing(title, hour, &why_not))
}

pub fn missing(title: &str, hour: i32, reason: &str) -> Tooltip {
    Tooltip::new(title, Some(hour), vec![TipRow::new(crate::missing::DATA_MISSING, TipValue::NotRecorded(why(reason)))], NOWHERE)
}

fn unit_of(descriptor: &Descriptor, key: &str) -> Option<&'static str> {
    descriptor.columns.iter().find(|spec| spec.key == key || (spec.family && key.starts_with(spec.key))).and_then(|spec| spec.unit)
}

fn label_of(descriptor: &Descriptor, key: &str) -> &'static str {
    descriptor.columns.iter().find(|spec| spec.key == key).map_or("", |spec| spec.label)
}

const OPTIONS_SHOWN: FormatOptions<'static> = FormatOptions { figure: None, compact: false };

fn shown(cell: &Cell, format: &widget_core::Format, unit: Option<&str>) -> TipValue {
    match cell {
        Cell::Value(value) => format_value(value, format, &OPTIONS_SHOWN).map_or_else(|_| TipValue::NotRecorded(why(NO_ROW)), |formatted| TipValue::of(&formatted).unit(unit)),
        Cell::Text(text) => TipValue::of(&format_text(text, &OPTIONS_SHOWN)),
        Cell::Int(n) => TipValue::Figure(n.to_string()),
        _ => TipValue::NotRecorded(why(NO_ROW)),
    }
}

fn text_of(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str().to_owned()),
        _ => None,
    }
}

fn cell_row(descriptor: &Descriptor, table: &Table, row: usize, key: &str) -> TipRow {
    let label = label_of(descriptor, key);
    let Some(at) = table.column(key) else { return TipRow::new(label, TipValue::NotRecorded(why(NO_ROW))) };
    TipRow::new(label, shown(&table.rows()[row].cells[at], &table.columns()[at].format, unit_of(descriptor, key)))
}

fn name_at(table: &Table, row: usize) -> Option<String> {
    table.column(dataset::NAME.key).and_then(|at| text_of(&table.rows()[row].cells[at]))
}

fn one(source: &dyn Source, descriptor: &'static Descriptor, hour: i32) -> Result<Arc<State>, String> {
    let state = source.tables(&[descriptor], hour).into_iter().next().unwrap_or_else(|| Err(NO_ROW.to_owned()))?;
    match &state.missing {
        Some(why_not) => Err(why_not.to_string()),
        None => Ok(state),
    }
}

enum Market {
    Contract(String),
    Request(String),
    Inventory(String),
}

fn market_subject(subject: &str) -> Option<Market> {
    use native_economy::market::{CONTRACT_SUBJECT, INVENTORY_SUBJECT, REQUEST_SUBJECT};
    if let Some(key) = subject.strip_prefix(CONTRACT_SUBJECT) {
        return Some(Market::Contract(key.to_owned()));
    }
    if let Some(key) = subject.strip_prefix(REQUEST_SUBJECT) {
        return Some(Market::Request(key.to_owned()));
    }
    subject.strip_prefix(INVENTORY_SUBJECT).map(|key| Market::Inventory(key.to_owned()))
}

fn market(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    use native_economy::contracts::CONTRACTS;
    use native_economy::inventory::INVENTORY;
    use native_economy::requests::REQUESTS;
    let subject = market_subject(subject).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let (descriptor, key) = match &subject {
        Market::Contract(key) => (&CONTRACTS, key),
        Market::Request(key) => (&REQUESTS, key),
        Market::Inventory(key) => (&INVENTORY, key),
    };
    let state = one(source, descriptor, hour)?;
    let table = &state.table;
    let row = table.position(&RowKey::new(key.clone())).ok_or_else(|| NO_ROW.to_owned())?;
    let name = name_at(table, row);
    let named = |row: TipRow, label: &str| TipRow { label: label.to_owned(), ..row };
    let party = |key: &str| table.column(key).and_then(|at| text_of(&table.rows()[row].cells[at]));
    let mut rows = Vec::new();
    let title = match &subject {
        Market::Contract(_) => {
            rows.push(named(cell_row(descriptor, table, row, dataset::NAME.key), "Seller"));
            for key in ["buyer", "equipment", "price", "convoys", "convoys-needed", "collected", "deliveries"] {
                rows.push(cell_row(descriptor, table, row, key));
            }
            format!("{} → {}", name.as_deref().unwrap_or(crate::missing::DASH), party("buyer").as_deref().unwrap_or(crate::missing::DASH))
        }
        Market::Request(_) => {
            rows.push(named(cell_row(descriptor, table, row, dataset::NAME.key), "Buyer"));
            for key in ["seller", "equipment", "amount", "level"] {
                rows.push(cell_row(descriptor, table, row, key));
            }
            format!("{} → {}", party("seller").as_deref().unwrap_or(crate::missing::DASH), name.as_deref().unwrap_or(crate::missing::DASH))
        }
        Market::Inventory(key) => {
            rows.push(named(cell_row(descriptor, table, row, dataset::NAME.key), "Seller"));
            rows.push(heading(LISTED));
            let seller = key.split_once(':').map_or(key.as_str(), |(seller, _)| seller);
            for (at, listed) in table.rows().iter().enumerate().filter(|(_, listed)| listed.key.as_str().split_once(':').is_some_and(|(of, _)| of == seller)) {
                let mut design = named(cell_row(descriptor, table, at, "amount"), &table.column("equipment").and_then(|column| text_of(&listed.cells[column])).unwrap_or_else(|| crate::missing::DASH.to_owned()));
                design.indent = true;
                design.strong = at == row;
                rows.push(design);
                rows.push(indented(named(cell_row(descriptor, table, at, "level"), PRICE_LEVEL)));
            }
            format!("{}: market", name.as_deref().unwrap_or(crate::missing::DASH))
        }
    };
    match subject {
        Market::Contract(_) | Market::Request(_) => {
            rows.push(refused(OTHER_DESIGNS, TERMS_BEYOND_FIRST));
            rows.push(refused(FACTORY, FACTORY_ASSIGNMENT));
            rows.push(refused(SUBSIDIES_LABEL, SUBSIDIES));
        }
        Market::Inventory(_) => {
            rows.push(refused(SUBSIDIES_LABEL, SUBSIDIES));
            rows.push(refused(BALANCE_LABEL, SUBSIDY_BALANCE));
            rows.push(refused(ACCESS_LABEL, MARKET_ACCESS));
        }
    }
    Ok(Tooltip::new(title, Some(hour), rows, NOWHERE))
}

fn ranked(value: &Value) -> Option<widget_core::Fixed> {
    match value {
        Value::Known(known) => Some(known.get()),
        Value::Zero => Some(widget_core::Fixed::ZERO),
        Value::Partial { value, .. } => Some(*value),
        Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_) => None,
    }
}

fn air(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    use native_air::losses::{CAUSE_PREFIX, LOSSES, TAKEN_COL};
    let state = one(source, &LOSSES, hour)?;
    let table = &state.table;
    let row = table.position(&RowKey::new(subject)).ok_or_else(|| NO_ROW.to_owned())?;
    let name = name_at(table, row);
    let mut rows = vec![TipRow { label: COUNTRY.to_owned(), ..cell_row(&LOSSES, table, row, dataset::NAME.key) }, cell_row(&LOSSES, table, row, TAKEN_COL.key)];
    let mut causes: Vec<(usize, Option<widget_core::Fixed>)> = table
        .columns()
        .iter()
        .enumerate()
        .filter(|(_, column)| column.key.starts_with(CAUSE_PREFIX))
        .map(|(at, _)| (at, table.rows()[row].cells[at].value().and_then(ranked)))
        .collect();
    causes.sort_by(|(a, left), (b, right)| right.cmp(left).then(a.cmp(b)));
    for (at, _) in causes {
        let column = &table.columns()[at];
        rows.push(indented(TipRow::new(column.label.as_ref(), shown(&table.rows()[row].cells[at], &column.format, unit_of(&LOSSES, &column.key)))));
    }
    rows.push(refused(SCOPE_LABEL, SCOPE));
    Ok(Tooltip::new(format!("{} aircraft loss causes", name.as_deref().unwrap_or(subject)), Some(hour), rows, NOWHERE))
}

fn labels_of(state: Result<Arc<State>, String>) -> Labels {
    let side = match state {
        Ok(state) => Side::Read(state),
        Err(why_not) => Side::Without(Arc::from(why_not)),
    };
    Labels::of(&Beside::new(&[LABELS], std::slice::from_ref(&side)))
}

fn who(labels: &Labels, slot: u64) -> TipValue {
    TipValue::of(&format_text(&labels.who(slot).0, &OPTIONS_SHOWN))
}

fn reserve(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    use native_wars::occupation_reserve::OCCUPATION_RESERVE;
    use views::series::{KEY, PART, SLOT, split};
    let holder = native_wars::occupation_reserve_views::holder_slot(subject).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let mut read = source.tables(&[&OCCUPATION_RESERVE, &dataset::countries::COUNTRIES], hour).into_iter();
    let state = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()))?;
    if let Some(why_not) = &state.missing {
        return Err(why_not.to_string());
    }
    let labels = labels_of(read.next().unwrap_or_else(|| Err(NO_ROW.to_owned())));
    let table = &state.table;
    let key = table.column(KEY).ok_or_else(|| NO_ROW.to_owned())?;
    let value = table.columns().iter().position(|column| ![dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, SLOT, PART, KEY].contains(&&*column.key)).ok_or_else(|| NO_ROW.to_owned())?;
    let format = table.columns()[value].format.clone();
    let entries: Vec<(u32, Value)> = table
        .rows()
        .iter()
        .filter_map(|row| row.cells[key].int().map(|raw| (split(raw as u64), row.cells[value].value().cloned().unwrap_or_else(|| Value::NotRecorded(why(NO_ROW))))))
        .filter(|((slot, _), _)| *slot == holder)
        .map(|((_, source), value)| (source, value))
        .collect();
    if entries.is_empty() {
        return Err(NO_ROW.to_owned());
    }
    let total = entries.iter().try_fold(widget_core::Fixed::ZERO, |sum, (_, value)| match value {
        Value::Known(known) => sum.checked_add(known.get()).ok(),
        Value::Zero => Some(sum),
        _ => None,
    });
    let total = total.map_or_else(|| Value::NotRecorded(why(RAW_ENTRIES)), Value::known);
    let entry = |source: u32, value: &Value| TipRow { value: shown(&Cell::Value(value.clone()), &format, None), ..TipRow::new(text_of_tip(&who(&labels, u64::from(source))), TipValue::Text(String::new())) };
    let mut rows = vec![TipRow::new(RESERVE_HELD, shown(&Cell::Value(total), &format, None)).strong()];
    let negative = |value: &Value| ranked(value).is_some_and(|n| n < widget_core::Fixed::ZERO);
    rows.extend(entries.iter().filter(|(_, value)| !negative(value)).map(|(source, value)| indented(entry(*source, value))));
    if entries.iter().any(|(_, value)| negative(value)) {
        rows.push(heading(NEGATIVE));
        rows.extend(entries.iter().filter(|(_, value)| negative(value)).map(|(source, value)| indented(entry(*source, value))));
    }
    rows.push(refused(ENTRIES_LABEL, RAW_ENTRIES));
    let holder_name = text_of_tip(&who(&labels, holder));
    Ok(Tooltip::new(format!("{holder_name} occupation reserve"), Some(hour), rows, NOWHERE))
}

fn text_of_tip(value: &TipValue) -> String {
    match value {
        TipValue::Figure(text) | TipValue::Text(text) => text.clone(),
        TipValue::Partial { figure, .. } => figure.clone(),
        TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) => crate::missing::DASH.to_owned(),
    }
}

fn occurrence(source: &dyn Source, descriptor: &'static Descriptor, subject: &str, hour: i32) -> Result<LogRow, String> {
    let (born, id, position) = native_politics::feed_log_views::parse_subject(subject).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let wanted = |page: &Page| page.rows.iter().find(|row| (row.occurrence.born, row.occurrence.id) == (born, id)).cloned();
    let newest = source.page(descriptor, hour, 0)?;
    if let Some(found) = wanted(&newest) {
        return Ok(found);
    }
    let offset = newest.total.checked_sub(position + 1).ok_or_else(|| NOT_IN_LOG.to_owned())?;
    wanted(&source.page(descriptor, hour, offset)?).ok_or_else(|| NOT_IN_LOG.to_owned())
}

fn log_value(cell: &Cell) -> TipValue {
    shown(cell, &widget_core::Format::Integer, None)
}

fn date(cell: &Cell) -> TipValue {
    match cell {
        Cell::Int(at) => i32::try_from(*at).map_or_else(|_| TipValue::NotRecorded(why(NO_ROW)), |at| TipValue::Text(widget_core::date::format_date_time(at))),
        other => log_value(other),
    }
}

fn party(labels: &Labels, cell: &Cell) -> TipValue {
    match cell {
        Cell::Int(slot) => u64::try_from(*slot).map_or_else(|_| TipValue::NotRecorded(why(NO_ROW)), |slot| who(labels, slot)),
        other => log_value(other),
    }
}

fn countries(source: &dyn Source, hour: i32) -> Labels {
    labels_of(source.tables(&[&dataset::countries::COUNTRIES], hour).into_iter().next().unwrap_or_else(|| Err(NO_ROW.to_owned())))
}

fn event(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let row = occurrence(source, &CHOICES, subject, hour)?;
    let labels = countries(source, hour);
    let cells = &row.occurrence.cells;
    let choice_value = match &cells[choice::OPTION] {
        Cell::Value(Value::NotApplicable(_)) => TipValue::Text(native_politics::feed_logs::AWAITING.to_owned()),
        other => log_value(other),
    };
    let rows = vec![
        TipRow::new(COUNTRY, party(&labels, &cells[choice::RECEIVER])),
        TipRow::new(FROM, party(&labels, &cells[choice::SENDER])),
        TipRow::new(KIND, log_value(&cells[choice::KIND])),
        TipRow::new(FIRED, date(&cells[choice::DATE])),
        TipRow::new(DESCRIPTION, log_value(&cells[choice::DESCRIPTION])),
        TipRow::new(CHOICE, choice_value),
        TipRow::new(CHOSEN, date(&cells[choice::RESOLVED])),
        refused(OPTIONS_LABEL, OPTIONS),
        refused(OFFERED_LABEL, OFFERED),
        refused(EFFECTS_LABEL, EFFECTS),
        refused(KEY_LABEL, EVENT_KEY),
    ];
    let title = text_of(&cells[choice::NAME]).unwrap_or_else(|| title(EVENT).unwrap_or(EVENT).to_owned());
    Ok(Tooltip::new(title, Some(hour), rows, NOWHERE))
}

fn decision_window(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let row = occurrence(source, &DECISIONS, subject, hour)?;
    let labels = countries(source, hour);
    let cells = &row.occurrence.cells;
    let days = |cell: &Cell| shown(cell, &widget_core::Format::Integer, Some("days"));
    let mut rows = vec![
        TipRow::new(COUNTRY, party(&labels, &cells[decision::ACTOR])),
        TipRow::new(TARGET, party(&labels, &cells[decision::TARGET])),
        TipRow::new(CATEGORY, log_value(&cells[decision::CATEGORY])),
        TipRow::new(STARTED, date(&cells[decision::DATE])),
        TipRow::new(STATUS, log_value(&cells[decision::STATUS])),
        TipRow::new(TIMER, days(&cells[decision::TIMER])),
        TipRow::new(TIME_LEFT, days(&Cell::Value(native_politics::feed_log_views::days_left(cells, hour)))),
        TipRow::new(PP_COST, shown(&cells[decision::PP_COST], &widget_core::Format::Amount, Some("PP"))),
        TipRow::new(CP_COST, shown(&cells[decision::CP_COST], &widget_core::Format::Amount, Some("CP"))),
        refused(MISSION_LABEL, MISSION_STATE),
        refused(PLACE_LABEL, PLACE),
        refused(DESCRIPTION, DECISION_EFFECTS),
        refused(KEY_LABEL, DECISION_KEY),
    ];
    if !row.occurrence.children.is_empty() {
        rows.push(heading(HISTORY));
        for child in &row.occurrence.children {
            rows.push(indented(TipRow::new(widget_core::date::format_date_time(child.hour), log_value(&child.cells[decision::NAME]))));
        }
    }
    let title = text_of(&cells[decision::NAME]).unwrap_or_else(|| title(DECISION).unwrap_or(DECISION).to_owned());
    Ok(Tooltip::new(title, Some(hour), rows, NOWHERE))
}

#[derive(Clone)]
pub struct Job {
    pub id: DetailId,
    pub ticket: u64,
    pub endpoint: String,
    pub subject: String,
    pub hour: i32,
    pub handle: Option<Arc<Handle>>,
}

struct Held {
    hour: i32,
    ticket: u64,
    handle: Option<Arc<Handle>>,
    links: Vec<(usize, super::projects::Link)>,
}

#[derive(Default)]
pub struct Readers {
    held: BTreeMap<DetailId, Held>,
    next: u64,
}

impl Readers {
    pub fn follow(&mut self, details: &Details) -> Vec<Job> {
        let open: Vec<&app_state::details::Window> = details.windows().iter().filter(|window| hosted(&window.endpoint)).collect();
        self.held.retain(|id, _| open.iter().any(|window| window.id == *id));
        let mut jobs = Vec::new();
        for window in open {
            if self.held.get(&window.id).is_some_and(|held| held.hour == window.hour) {
                continue;
            }
            self.next += 1;
            let handle = self.held.get(&window.id).and_then(|held| held.handle.clone());
            self.held.insert(window.id, Held { hour: window.hour, ticket: self.next, handle: handle.clone(), links: Vec::new() });
            jobs.push(Job { id: window.id, ticket: self.next, endpoint: window.endpoint.clone(), subject: window.subject.clone(), hour: window.hour, handle });
        }
        jobs
    }

    pub fn loaded(&mut self, id: DetailId, ticket: u64, handle: Option<Arc<Handle>>, links: Vec<(usize, super::projects::Link)>) -> bool {
        let Some(held) = self.held.get_mut(&id).filter(|held| held.ticket == ticket) else { return false };
        if held.handle.is_none() {
            held.handle = handle;
        }
        held.links = links;
        true
    }

    pub fn link(&self, id: DetailId, row: usize) -> Option<&super::projects::Link> {
        self.held.get(&id)?.links.iter().find(|(at, _)| *at == row).map(|(_, link)| link)
    }

    pub fn holds(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }
}

pub type Ran = (Option<Arc<Handle>>, Tooltip, Vec<(usize, super::projects::Link)>);

pub fn run(job: &Job, branch: impl FnOnce() -> Result<Arc<Live>, String>) -> Ran {
    let title = title(&job.endpoint).unwrap_or("");
    let handle = match job.handle.clone() {
        Some(handle) => Ok(handle),
        None => branch().and_then(|live| Handle::over(&live).map(Arc::new).ok_or_else(|| NO_READER.to_owned())),
    };
    match handle {
        Ok(handle) if job.endpoint == super::factory_parts::DETAIL => {
            let facts = super::factory_parts::read(&handle, &job.subject, job.hour);
            (Some(handle), facts, Vec::new())
        }
        Ok(handle) if super::projects::kind(&job.endpoint).is_some() => {
            let (facts, links) = super::projects::read(&handle, &job.endpoint, &job.subject, job.hour);
            (Some(handle), facts, links)
        }
        Ok(handle) => {
            let facts = read(&*handle, &job.endpoint, &job.subject, job.hour);
            (Some(handle), facts, Vec::new())
        }
        Err(why_not) => (None, missing(title, job.hour, &why_not), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::Machine;
    use app_state::details::{Area, DetailsEvent, Opening, Origin, Shown};
    use dataset::log::{Child, Occurrence};
    use dataset::log_read::{Ask as PageAsk, Cost};
    use widget_core::model::Column;
    use widget_core::{Fixed, Text};

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let folder = Folder(std::env::temp_dir().join(format!("bp-reader-windows-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder.0);
        std::fs::create_dir_all(&folder.0).unwrap();
        folder
    }

    const SUBJECTS: [(&str, &str); 5] = [(MARKET, "contract:1"), (AIR, "ZZA#7"), (RESERVE, "ZZA#7"), (EVENT, "0-0@0"), (DECISION, "0-0@0")];

    fn opening(endpoint: &str, subject: &str, shown: &Shown, hour: i32) -> Opening {
        Opening {
            endpoint: endpoint.to_owned(),
            subject: subject.to_owned(),
            title: subject.to_owned(),
            from: Origin::Chrome,
            source: None,
            size: SIZE,
            fit: Fit::Anchored,
            shown: shown.clone(),
            hour,
            stamp: 0,
            parent: None,
            pauses: false,
            playing: false,
        }
    }

    fn text(words: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(words).unwrap()))
    }

    fn missing_shows_a_dash(facts: &Tooltip) {
        for row in &facts.rows {
            if matches!(row.value, TipValue::NotRecorded(_) | TipValue::NotApplicable(_)) {
                assert_eq!(crate::details::layout::value_text(&row.value).0, crate::missing::DASH, "{}: a missing value is a dash", row.label);
            }
        }
    }

    #[test]
    fn each_reader_window_asks_its_own_reader_once_for_its_hour_and_leaves_no_interest_when_closed() {
        let folder = folder("asks");
        let path = folder.0.join("native.battleplan");
        dashboard_base::test_fixtures::bakeable_native_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        let opened = crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
        let branch = opened.recording.branches[0].id;
        let dashboard = opened.native.live(branch).unwrap();
        let reader = opened.native.reader().clone();
        let before = reader.interest_held();
        let shown = Shown { recording: opened.recording.id.clone(), revision: opened.recording.revision, branch };
        let mut details = Details::default();
        let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
        let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
        for (endpoint, subject) in SUBJECTS {
            let _ = details.step(DetailsEvent::Open(opening(endpoint, subject, &shown, 12)));
        }
        let mut readers = Readers::default();
        let jobs = readers.follow(&details);
        assert_eq!(jobs.len(), SUBJECTS.len(), "each open window asks for its first picture");
        let mut kept = Vec::new();
        for job in &jobs {
            let (handle, facts, links) = run(job, || Ok(Arc::clone(&dashboard)));
            let handle = handle.expect("the window holds a handle on the reader");
            assert!(!std::ptr::eq(handle.live(), Arc::as_ptr(&dashboard)), "{}: the window's handle is its own, not the dashboard's", job.endpoint);
            assert!(facts.rows.iter().all(|row| !matches!(row.value, TipValue::Pending(_))), "{}: the first picture is read, never left waiting", job.endpoint);
            missing_shows_a_dash(&facts);
            assert!(links.is_empty(), "{}: a row window offers no window inside it", job.endpoint);
            assert!(readers.loaded(job.id, job.ticket, Some(Arc::clone(&handle)), links));
            kept.push((job.endpoint.clone(), handle.counts()));
        }
        assert!(reader.interest_held().len() > before.len(), "the windows' tables are the reader's interest while they are open");
        assert!(readers.follow(&details).is_empty(), "the same hour again asks nothing");
        for (job, (endpoint, counts)) in jobs.iter().zip(&kept) {
            let held = readers.held.get(&job.id).and_then(|held| held.handle.clone()).unwrap();
            assert_eq!(held.counts(), *counts, "{endpoint}: nothing more was read for the same hour");
        }
        drop(jobs);
        for id in details.windows().iter().map(|window| window.id).collect::<Vec<_>>() {
            let _ = details.step(DetailsEvent::Close(id));
        }
        assert!(readers.follow(&details).is_empty());
        assert_eq!(reader.interest_held(), before, "closing every window leaves no interest of theirs");
    }

    #[test]
    fn the_reader_windows_show_what_their_datasets_hold_at_a_spread_of_hours_in_both_formats() {
        use native_air::losses::LOSSES;
        use native_economy::contracts::CONTRACTS;
        use native_economy::inventory::INVENTORY;
        use native_economy::requests::REQUESTS;
        use native_wars::occupation_reserve::OCCUPATION_RESERVE;
        let folder = folder("formats");
        let (old_path, new_path) = (folder.0.join("old.battleplan"), folder.0.join("native.battleplan"));
        dashboard_base::test_fixtures::bakeable_recording(&old_path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        dashboard_base::test_fixtures::bakeable_native_recording(&new_path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        let (old_recording, old_reader) = crate::io::open(&old_path, &folder.0.join("cache"), &app_state::session::Joins::new()).unwrap();
        let old = old_reader.live(old_recording.branches[0].id, &folder.0.join("content")).unwrap();
        let opened = crate::native::Native::open(&new_path, crate::native::campaign(&new_path).unwrap(), &app_state::session::Joins::new()).unwrap();
        let window = Handle::over(&opened.native.live(opened.recording.branches[0].id).unwrap()).unwrap();
        let (mut compared, mut held) = (0, 0);
        for hour in [0, 11, 23, 36, 47] {
            let mut subjects: Vec<(&str, String)> = SUBJECTS.iter().map(|(endpoint, subject)| (*endpoint, (*subject).to_owned())).collect();
            for (descriptor, endpoint, prefix) in [(&CONTRACTS, MARKET, "contract:"), (&REQUESTS, MARKET, "request:"), (&INVENTORY, MARKET, "inventory:"), (&LOSSES, AIR, ""), (&OCCUPATION_RESERVE, RESERVE, "")] {
                if let Ok(state) = one(&window, descriptor, hour) {
                    subjects.extend(state.table.rows().iter().map(|row| (endpoint, format!("{prefix}{}", row.key.as_str()))));
                }
            }
            for (endpoint, subject) in subjects {
                let shown = read(&window, endpoint, &subject, hour);
                missing_shows_a_dash(&shown);
                if matches!(endpoint, EVENT | DECISION) {
                    continue;
                }
                let other = read(&*old, endpoint, &subject, hour);
                assert_eq!((&shown.title, values(&shown)), (&other.title, values(&other)), "{endpoint} {subject} at hour {hour}: the window shows what its dataset holds on either format");
                compared += 1;
                held += usize::from(shown.rows.first().is_some_and(|row| row.label != crate::missing::DATA_MISSING));
            }
        }
        assert!(compared >= 15, "every at-hour window was compared at every hour ({compared})");
        println!("READER WINDOWS COMPARED: {compared}, showing a row: {held}");
    }

    struct Fake {
        tables: Vec<(&'static str, Arc<State>)>,
        page: Option<Page>,
    }

    impl Source for Fake {
        fn tables(&self, descriptors: &[&'static Descriptor], _: i32) -> Vec<Result<Arc<State>, String>> {
            descriptors.iter().map(|descriptor| self.tables.iter().find(|(name, _)| *name == descriptor.name).map(|(_, state)| Arc::clone(state)).ok_or_else(|| NO_ROW.to_owned())).collect()
        }

        fn page(&self, _: &'static Descriptor, _: i32, _: u64) -> Result<Page, String> {
            self.page.clone().ok_or_else(|| NOT_IN_LOG.to_owned())
        }
    }

    fn state(descriptor: &Descriptor, rows: Vec<(&str, Vec<Cell>)>) -> Arc<State> {
        let mut table = Table::new(descriptor.columns.iter().map(|column| Column::new(column.key, column.label)).collect());
        for (key, cells) in rows {
            table.push(RowKey::new(key), cells).unwrap();
        }
        Arc::new(State::new(table))
    }

    fn known(n: i64) -> Cell {
        Cell::Value(Value::known(Fixed::from(n)))
    }

    fn page(cells: Vec<Cell>, children: Vec<Child>) -> Page {
        let occurrence = Occurrence { born: 3, id: 9, index: Vec::new(), cells, children, amended: None };
        Page { hour: 20, ask: PageAsk { offset: 0, limit: 1, filter: None }, total: 1, bounded: false, rows: vec![LogRow { position: 0, occurrence }], gaps: Vec::new(), light: None, cost: Cost::default() }
    }

    fn values(facts: &Tooltip) -> Vec<(String, String)> {
        facts.rows.iter().map(|row| (row.label.clone(), crate::details::layout::value_text(&row.value).0)).collect()
    }

    #[test]
    fn each_window_lays_out_its_rows_values_and_named_refusals_from_its_datasets() {
        use native_economy::contracts::CONTRACTS;
        use native_economy::inventory::INVENTORY;
        let dash = crate::missing::DASH.to_owned();
        let not_recorded = || Cell::Value(Value::NotRecorded(why("not recorded here")));
        let contract = state(&CONTRACTS, vec![("5", vec![text("Zedland"), Cell::Empty, Cell::Empty, text("ZZA"), text("Bexmark"), Cell::Empty, text("Rifle"), Cell::Empty, not_recorded(), known(2), known(3), known(40), known(1)])]);
        let facts = read(&Fake { tables: vec![(CONTRACTS.name, contract)], page: None }, MARKET, "contract:5", 20);
        assert_eq!(facts.title, "Zedland → Bexmark");
        let shown = values(&facts);
        assert_eq!(shown[..3], [("Seller".to_owned(), "Zedland".to_owned()), ("Buyer".to_owned(), "Bexmark".to_owned()), ("Equipment".to_owned(), "Rifle".to_owned())]);
        assert_eq!(shown[3], ("Price".to_owned(), dash.clone()), "a price the terms hold none for is a dash");
        assert_eq!(shown[shown.len() - 3..], [(OTHER_DESIGNS.to_owned(), dash.clone()), (FACTORY.to_owned(), dash.clone()), (SUBSIDIES_LABEL.to_owned(), dash.clone())]);
        assert!(matches!(&facts.rows[facts.rows.len() - 2].value, TipValue::NotApplicable(name) if name.as_str() == FACTORY_ASSIGNMENT), "a refused part carries its name");

        let listing = |item: &str, amount: i64| vec![text("Zedland"), Cell::Empty, Cell::Empty, text("ZZA"), text(item), Cell::Empty, known(amount), text("Normal")];
        let inventory = state(&INVENTORY, vec![("701:4", listing("Rifle", 10)), ("701:6", listing("Truck", 5)), ("801:4", listing("Rifle", 7))]);
        let facts = read(&Fake { tables: vec![(INVENTORY.name, inventory)], page: None }, MARKET, "inventory:701:6", 20);
        let designs: Vec<(&str, bool)> = facts.rows.iter().filter(|row| row.indent && row.label != PRICE_LEVEL).map(|row| (row.label.as_str(), row.strong)).collect();
        assert_eq!(designs, [("Rifle", false), ("Truck", true)], "every design the seller lists, the clicked one marked, and no other seller's");

        let mut air = Table::new(vec![Column::new(dataset::NAME.key, "Name"), Column::new("taken", "Own losses"), Column::new("cause:1", "Shot down"), Column::new("cause:3", "Cause 3 (unproved)")]);
        air.push(RowKey::new("ZZA#7"), vec![text("Zedland"), known(7), known(3), known(4)]).unwrap();
        let facts = read(&Fake { tables: vec![(native_air::losses::LOSSES.name, Arc::new(State::new(air)))], page: None }, AIR, "ZZA#7", 20);
        let causes: Vec<&str> = facts.rows.iter().filter(|row| row.indent).map(|row| row.label.as_str()).collect();
        assert_eq!(causes, ["Cause 3 (unproved)", "Shot down"], "causes most first");

        let mut reserve = Table::new(vec![Column::new(views::series::KEY, "Key"), Column::new("manpower", "Reserve manpower")]);
        for (key, value) in [(2_i64, 1300), (3, -200), ((1 << 32) | 4, 500)] {
            reserve.push(RowKey::new(key.to_string()), vec![Cell::Int(key), known(value)]).unwrap();
        }
        let facts = read(&Fake { tables: vec![(native_wars::occupation_reserve::OCCUPATION_RESERVE.name, Arc::new(State::new(reserve)))], page: None }, RESERVE, "ZZA#0", 20);
        let shown = values(&facts);
        assert_eq!(shown[0], (RESERVE_HELD.to_owned(), "1,100".to_owned()), "the holder's total is the sum of its sources");
        assert!(shown.iter().any(|(label, _)| label == NEGATIVE), "a negative amount is listed apart");
        assert_eq!(facts.rows.iter().filter(|row| row.indent).count(), 2, "only this holder's sources");

        let awaiting = page(vec![known(5), text("Spring Floods"), text("Country event"), Cell::Int(7), Cell::Value(Value::NotApplicable(why("awaiting"))), Cell::Value(Value::NotApplicable(why("awaiting"))), Cell::Int(7), Cell::Value(Value::NotApplicable(why("none"))), text("Waters rise."), Cell::Empty], Vec::new());
        let facts = read(&Fake { tables: Vec::new(), page: Some(awaiting) }, EVENT, "3-9@0", 20);
        assert_eq!(facts.title, "Spring Floods");
        let shown = values(&facts);
        assert!(shown.contains(&(CHOICE.to_owned(), native_politics::feed_logs::AWAITING.to_owned())) && shown.contains(&(CHOSEN.to_owned(), dash.clone())));
        assert!(shown.contains(&(DESCRIPTION.to_owned(), "Waters rise.".to_owned())));

        let decided = page(
            vec![Cell::Int(3), text("Build Bridge"), text("Infrastructure"), Cell::Int(7), Cell::Value(Value::NotApplicable(why("none"))), text(native_politics::feed_logs::ACTIVE), known(30), Cell::Int(3), Cell::Int(7), known(50), Cell::Value(Value::NotApplicable(why("none"))), Cell::Empty],
            vec![Child { hour: 3, cells: vec![Cell::Int(3), text("Taken"), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty] }],
        );
        let facts = read(&Fake { tables: Vec::new(), page: Some(decided) }, DECISION, "3-9@0", 20);
        let shown = values(&facts);
        assert_eq!(facts.title, "Build Bridge");
        assert!(shown.contains(&(TIME_LEFT.to_owned(), "30 days".to_owned())), "time left at the window's hour by the view's own rule: {shown:?}");
        assert!(shown.contains(&(PLACE_LABEL.to_owned(), dash)) && shown.iter().any(|(label, value)| label == HISTORY && value.is_empty()));
        assert_eq!(read(&Fake { tables: Vec::new(), page: Some(page(Vec::new(), Vec::new())) }, DECISION, "4-1@0", 20).rows[0].label, crate::missing::DATA_MISSING, "another occurrence is not shown as this one");
    }
}
