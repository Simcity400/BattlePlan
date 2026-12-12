use std::sync::Arc;

use app_state::details::Fit;
use dataset::State;
use native_economy::detail::fuel_day::{self as day, FUEL_DAY};
use native_economy::fuel_branches::FUEL_BRANCHES;
use native_economy::fuel_consumers::{FUEL_CONSUMERS, RECEIVED as CONSUMER_RECEIVED, REQUESTED, branch_key, consumer_key};
use native_politics::detail::stability_parts::{self as parts, STABILITY_PARTS};
use native_politics::stability_names as part_names;
use views::series::{KEY, Labels, SLOT, part_key};
use views::{Beside, Side};
use widget_data::format::{FormatOptions, format_value};
use widget_data::model::{Cell, Table};
use widget_data::tooltip::{TipRow, TipValue, Tooltip};
use widget_data::{Fixed, Format, NumberFormat, Percent, Ratio, Reason, TextValue, Value};

use super::Spec;
use super::reader::Source;

pub const FUEL: &str = native_economy::fuel_view::DETAIL;
pub const BRANCH: &str = native_economy::fuel_branches_view::DETAIL;
pub const STABILITY: &str = native_politics::stability_view::DETAIL;
pub const NAVY: &str = native_world::navy::DETAIL;
pub const ENDPOINTS: [&str; 4] = [FUEL, BRANCH, STABILITY, NAVY];

const SIZE: (f32, f32) = (420.0, 560.0);
const NOWHERE: scene_marks::Rect = scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0);
const fn spec(endpoint: &'static str) -> Spec {
    Spec { endpoint, size: SIZE, fit: Fit::Anchored, pauses: false, facts: false }
}
pub const SPECS: [Spec; 4] = [spec(FUEL), spec(BRANCH), spec(STABILITY), spec(NAVY)];

pub const HISTORY: &str = "fuel: a history over hours is not read on the reader; the window's query is assembled at one hour";
pub const DEMAND_PARTS: &str = "fuel: each consumer's own demand is held in FuelDemandParts and read by no query yet";
pub const BAD_SUBJECT: &str = "the window's subject names no country";
pub const NO_ROW: &str = "the country is not in the fuel query at this hour";
pub const NO_BRANCH: &str = "the branch is not in economy.fuel-consumers at this hour";

pub const FUEL_LABEL: &str = "Fuel";
pub const CAPACITY_LABEL: &str = "Capacity";
pub const FULL_LABEL: &str = "Full";
pub const DAY_LABEL: &str = "Day Read";
pub const GAINED_LABEL: &str = "Gained (Own Production)";
pub const OTHER_LABEL: &str = "Other";
pub const BURNED_LABEL: &str = "Burned";
pub const CONVERSION_LABEL: &str = "Hourly Conversion Difference";
pub const NET_LABEL: &str = "Net";
pub const DEMAND_LABEL: &str = "Demand per Day";
pub const KNOWN_LABEL: &str = "Known Demand per Day";
pub const POSITIVE_LABEL: &str = "Positive Demand per Day";
pub const REQUESTED_LABEL: &str = "Requested per Day";
pub const RECEIVED_LABEL: &str = "Received per Day";
pub const SHARE_LABEL: &str = "Received Share";
pub const RECIPIENTS: &str = "recipients";
pub const HISTORY_LABEL: &str = "History";
pub const CONSUMERS_LABEL: &str = "Each Consumer's Demand";

pub const STABILITY_HISTORY: &str = "stability: the parts over time and the next or previous change are not read on the reader; the window's query is assembled at one hour";
pub const NOT_DRAWN: &str = "none of the chart's countries is drawn at this hour";
pub const NO_PARTS: &str = "No breakdown was recorded for this date";
pub const STABILITY_TITLE: &str = "What makes up stability and war support";
pub const CHOOSE_PROMPT: &str = "Choose a country from the drawn lines for this moment.";
pub const MEASURE_LABELS: [&str; 2] = ["Stability", "War Support"];

pub fn title(endpoint: &str) -> Option<&'static str> {
    match endpoint {
        FUEL => Some("Fuel"),
        BRANCH => Some("Fuel By Branch"),
        STABILITY => Some(STABILITY_TITLE),
        NAVY => Some(super::navy::TITLE),
        _ => None,
    }
}

pub fn read(source: &dyn Source, endpoint: &str, subject: &str, hour: i32) -> Result<Tooltip, String> {
    match endpoint {
        FUEL => fuel(source, subject, hour),
        BRANCH => branch(source, subject, hour),
        STABILITY => stability(source, subject, hour),
        NAVY => super::navy::read(source, subject, hour),
        _ => Err(BAD_SUBJECT.to_owned()),
    }
}

pub fn pick(endpoint: &str, facts: &Tooltip, row: usize) -> Option<widget_data::family::Open> {
    let (tag, hour) = choice(endpoint, facts, row)?;
    Some(widget_data::family::Open::new(STABILITY, tag).at(hour))
}

pub(super) fn choice<'a>(endpoint: &str, facts: &'a Tooltip, row: usize) -> Option<(&'a str, i32)> {
    if endpoint != STABILITY || facts.title != STABILITY_TITLE || facts.rows.first().map(|first| first.label.as_str()) != Some(CHOOSE_PROMPT) || row == 0 {
        return None;
    }
    match &facts.rows.get(row)?.value {
        TipValue::Text(tag) if !tag.is_empty() => Some((tag.as_str(), facts.hour?)),
        _ => None,
    }
}

pub(super) fn why(text: &str) -> Reason {
    dataset::rows::reason(text)
}

pub(super) fn refused(label: &str, name: &str) -> TipRow {
    TipRow::new(label, TipValue::NotApplicable(why(name)))
}

pub(super) const SHOWN: FormatOptions<'static> = FormatOptions { figure: None, compact: false };

pub fn amount(value: &Value) -> TipValue {
    format_value(value, &Format::Number(NumberFormat::new(2)), &SHOWN).map_or_else(|_| TipValue::NotRecorded(why(NO_ROW)), |formatted| TipValue::of(&formatted).unit(Some("Fuel")))
}

pub(super) fn label_text(text: Option<&TextValue>, fallback: &str) -> String {
    match text {
        Some(TextValue::Known(text) | TextValue::Partial { text, .. }) => text.as_str().to_owned(),
        _ => fallback.to_owned(),
    }
}

fn known(value: &Value) -> Option<Fixed> {
    match value {
        Value::Known(known) => Some(known.get()),
        Value::Zero => Some(Fixed::ZERO),
        _ => None,
    }
}

pub fn share(part: &Value, whole: &Value) -> Option<String> {
    let ratio = Ratio::of(known(part)?, known(whole)?).ok()??;
    let (numerator, denominator) = (ratio.numerator().checked_mul(1000)?, ratio.denominator());
    let tenths = (numerator.abs() * 2 + denominator.abs()) / (denominator.abs() * 2) * (numerator.signum() * denominator.signum());
    Some(format!("{}{}.{}%", if tenths < 0 { "-" } else { "" }, tenths.abs() / 10, tenths.abs() % 10))
}

fn with_share(part: &Value, whole: &Value) -> TipValue {
    match (amount(part), share(part, whole)) {
        (TipValue::Figure(figure), Some(share)) => TipValue::Figure(format!("{figure} ({share})")),
        (shown, _) => shown,
    }
}

pub(super) fn labels_of(state: Result<Arc<State>, String>) -> Labels {
    let side = match state {
        Ok(state) => Side::Read(state),
        Err(why_not) => Side::Without(Arc::from(why_not)),
    };
    let read = views::Read { dataset: &dataset::countries::COUNTRIES, params: &[] };
    Labels::of(&Beside::new(std::slice::from_ref(&read), std::slice::from_ref(&side)))
}

fn slot_in(key: &str) -> Option<u32> {
    let digits: String = key.split_once('#')?.1.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub fn slot_of(subject: &str, countries: Option<&State>) -> Option<u32> {
    let first = subject.split('/').next().unwrap_or(subject);
    if let Some(slot) = slot_in(first) {
        return Some(slot);
    }
    if let Ok(slot) = first.parse() {
        return Some(slot);
    }
    let prefix = format!("{first}#");
    countries?.table.rows().iter().find_map(|row| row.key.as_str().strip_prefix(&prefix).and_then(|slot| slot.parse().ok()))
}

fn index_of(subject: &str) -> Option<u32> {
    let last = subject.rsplit('/').next()?;
    last.strip_prefix("part").unwrap_or(last).parse().ok()
}

pub(super) fn value_at(table: &Table, row: usize, key: &str) -> Value {
    table.column(key).and_then(|at| table.rows()[row].cells[at].value().cloned()).unwrap_or_else(|| Value::NotRecorded(why(NO_ROW)))
}

pub(super) fn text_at(table: &Table, row: usize, key: &str) -> Option<TextValue> {
    table.column(key).and_then(|at| table.rows()[row].cells[at].text().cloned())
}

pub(super) fn int_at(table: &Table, row: usize, key: &str) -> Option<i64> {
    table.column(key).and_then(|at| table.rows()[row].cells[at].value().and_then(known)).and_then(|fixed| i64::try_from(fixed.trunc()).ok())
}

fn date(hour: Option<i64>) -> TipValue {
    hour.and_then(|hour| i32::try_from(hour).ok()).map_or_else(|| TipValue::NotRecorded(why(NO_ROW)), |hour| TipValue::Text(widget_data::date::format_date_time(hour)))
}

fn full(fuel: &Value, capacity: &Value) -> TipValue {
    match known(capacity).filter(|capacity| !capacity.is_zero()).and_then(|_| share(fuel, capacity)) {
        Some(share) => TipValue::Figure(share),
        None => TipValue::NotRecorded(why(NO_ROW)),
    }
}

fn recipients(table: &Table, slot: u32, kind: usize) -> Vec<TipRow> {
    let prefix = day::recipient_prefix(slot);
    let mut listed: Vec<(usize, Option<Fixed>)> = table
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, row)| row.key.as_str().starts_with(&prefix) && day::recipient_kind(&row.key) == Some(kind))
        .map(|(at, _)| (at, known(&value_at(table, at, day::AMOUNT))))
        .collect();
    listed.sort_by(|(a, left), (b, right)| right.cmp(left).then_with(|| table.rows()[*a].key.as_str().cmp(table.rows()[*b].key.as_str())));
    listed
        .into_iter()
        .map(|(at, _)| {
            let name = text_at(table, at, dataset::NAME.key).map_or_else(|| crate::missing::DASH.to_owned(), |name| label_text(Some(&name), crate::missing::DASH));
            TipRow { indent: true, ..TipRow::new(name, amount(&value_at(table, at, day::AMOUNT))) }
        })
        .collect()
}

fn read_two(source: &dyn Source, hour: i32) -> Result<(Arc<State>, Result<Arc<State>, String>), String> {
    let ask: [&dataset::Descriptor; 2] = [&FUEL_DAY, &dataset::countries::COUNTRIES];
    let mut read = source.tables(&ask, hour).into_iter();
    let state = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()))?;
    if let Some(why_not) = &state.missing {
        return Err(why_not.to_string());
    }
    Ok((state, read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()))))
}

pub(super) fn country_name(labels: &Labels, slot: u32) -> String {
    label_text(Some(&labels.who(u64::from(slot)).0), crate::missing::DASH)
}

fn fuel(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let (state, countries) = read_two(source, hour)?;
    let slot = slot_of(subject, countries.as_deref().ok()).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let labels = labels_of(countries);
    let table = &state.table;
    let row = table.position(&day::country_key(slot)).ok_or_else(|| NO_ROW.to_owned())?;
    let v = |key: &str| value_at(table, row, key);
    let label = |key: &str, fallback: &str| label_text(text_at(table, row, key).as_ref(), fallback);
    let (fuel, capacity, gained, burned) = (v(day::FUEL), v(day::CAPACITY), v(day::GAINED), v(day::BURNED));
    let mut rows = vec![
        TipRow::new(FUEL_LABEL, amount(&fuel)),
        TipRow::new(CAPACITY_LABEL, amount(&capacity)),
        TipRow::new(FULL_LABEL, full(&fuel, &capacity)),
        TipRow::new(DAY_LABEL, date(int_at(table, row, day::READ_HOUR))),
        TipRow::new(GAINED_LABEL, amount(&gained)).strong(),
    ];
    let awarded = !matches!(v(day::UNIDENTIFIED), Value::Known(_) | Value::Zero);
    if awarded {
        for (key, (column, literal)) in day::GAINS.iter().zip(day::LABELS.iter()) {
            rows.push(TipRow { indent: true, ..TipRow::new(label(column, literal), with_share(&v(key), &gained)) });
        }
    } else {
        rows.push(TipRow { indent: true, ..TipRow::new(OTHER_LABEL, with_share(&v(day::UNIDENTIFIED), &gained)) });
    }
    let (incoming_label, incoming_key) = day::LABELS[4];
    rows.push(TipRow::new(label(incoming_label, incoming_key), amount(&v(day::INCOMING))));
    rows.push(TipRow::new(BURNED_LABEL, amount(&burned)).strong());
    let consumers: Vec<String> = day::LABELS[7..].iter().map(|(column, literal)| label(column, literal)).collect();
    for (name, key) in consumers.iter().zip(day::RECEIVED) {
        rows.push(TipRow { indent: true, ..TipRow::new(name.as_str(), with_share(&v(key), &burned)) });
    }
    if awarded {
        for (key, (column, literal)) in [day::OUTGOING, day::FLAT].iter().zip(&day::LABELS[5..7]) {
            rows.push(TipRow { indent: true, ..TipRow::new(label(column, literal), with_share(&v(key), &burned)) });
        }
    }
    rows.push(TipRow { indent: true, ..TipRow::new(OTHER_LABEL, with_share(&v(day::OTHER), &burned)) });
    rows.push(TipRow { indent: true, ..TipRow::new(CONVERSION_LABEL, with_share(&v(day::CONVERSION), &burned)) });
    rows.push(TipRow::new(NET_LABEL, amount(&v(day::NET))).strong());
    for (kind, (name, key)) in consumers.iter().zip(day::RECEIVED).enumerate() {
        rows.push(TipRow::new(format!("{name} {RECIPIENTS}"), amount(&v(key))).strong());
        rows.extend(recipients(table, slot, kind));
    }
    rows.push(TipRow::new(DEMAND_LABEL, TipValue::Text(String::new())).strong());
    for (name, key) in consumers.iter().zip(day::DEMAND[0]) {
        rows.push(TipRow { indent: true, ..TipRow::new(name.as_str(), amount(&v(key))) });
    }
    rows.push(refused(HISTORY_LABEL, HISTORY));
    Ok(Tooltip::new(format!("{} fuel", country_name(&labels, slot)), Some(hour), rows, NOWHERE))
}

fn branch(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let ask: [&dataset::Descriptor; 4] = [&FUEL_DAY, &FUEL_CONSUMERS, &FUEL_BRANCHES, &dataset::countries::COUNTRIES];
    let mut read = source.tables(&ask, hour).into_iter();
    let mut next = || read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()));
    let (days, consumers, shares, countries) = (next(), next()?, next(), next());
    if let Some(why_not) = &consumers.missing {
        return Err(why_not.to_string());
    }
    let slot = slot_of(subject, countries.as_deref().ok()).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let index = index_of(subject).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let labels = labels_of(countries);
    let table = &consumers.table;
    let branch_row = table.position(&branch_key(index)).ok_or_else(|| NO_BRANCH.to_owned())?;
    let branch_name = label_text(text_at(table, branch_row, dataset::NAME.key).as_ref(), crate::missing::DASH);
    let consumer = table.position(&consumer_key(u64::from(slot), index));
    let figure = |key: &str| consumer.map_or_else(|| Value::NotRecorded(why(NO_BRANCH)), |row| value_at(table, row, key));
    let mut rows = vec![TipRow::new(REQUESTED_LABEL, amount(&figure(REQUESTED))), TipRow::new(RECEIVED_LABEL, amount(&figure(CONSUMER_RECEIVED)))];
    rows.push(TipRow::new(SHARE_LABEL, branch_share(shares.as_deref().ok(), slot, index)));
    let day_row = days.as_deref().ok().filter(|state| state.missing.is_none()).and_then(|state| state.table.position(&day::country_key(slot)).map(|row| (state, row)));
    let family = usize::try_from(index).ok().filter(|index| *index < day::DEMAND[0].len());
    for (label, measure) in [(DEMAND_LABEL, 0), (KNOWN_LABEL, 1), (POSITIVE_LABEL, 2)] {
        let value = match (day_row, family) {
            (Some((state, row)), Some(family)) => value_at(&state.table, row, day::DEMAND[measure][family]),
            _ => Value::NotRecorded(why(NO_ROW)),
        };
        rows.push(TipRow::new(label, amount(&value)));
    }
    let received = match (day_row, family) {
        (Some((state, row)), Some(family)) => value_at(&state.table, row, day::RECEIVED[family]),
        _ => Value::NotRecorded(why(NO_ROW)),
    };
    rows.push(TipRow::new(format!("{branch_name} {RECIPIENTS}"), amount(&received)).strong());
    if let (Some((state, _)), Some(family)) = (day_row, family) {
        rows.extend(recipients(&state.table, slot, family));
    }
    rows.push(refused(CONSUMERS_LABEL, DEMAND_PARTS));
    rows.push(refused(HISTORY_LABEL, HISTORY));
    Ok(Tooltip::new(format!("{} · {branch_name} fuel", country_name(&labels, slot)), Some(hour), rows, NOWHERE))
}

fn branch_share(shares: Option<&State>, slot: u32, index: u32) -> TipValue {
    let Some(table) = shares.filter(|state| state.missing.is_none()).map(|state| &state.table) else { return TipValue::NotRecorded(why(NO_ROW)) };
    let wanted = i64::try_from(part_key(u64::from(slot), index)).ok();
    let (Some(key), Some(column)) = (table.column(KEY), table.column(native_economy::fuel_branches::SHARE.key)) else { return TipValue::NotRecorded(why(NO_ROW)) };
    match table.rows().iter().find(|row| row.cells[key].int() == wanted).map(|row| &row.cells[column]) {
        Some(Cell::Value(value)) => format_value(value, &Format::Percent2, &SHOWN).map_or_else(|_| TipValue::NotRecorded(why(NO_ROW)), |formatted| TipValue::of(&formatted)),
        _ => TipValue::NotRecorded(why(NO_ROW)),
    }
}

pub fn effect(value: &Value, signed: bool) -> TipValue {
    let format = NumberFormat::new(1).fixed().percent(Percent::Fraction);
    let format = Format::Number(if signed { format.signed() } else { format });
    format_value(value, &format, &SHOWN).map_or_else(|_| TipValue::NotRecorded(why(NO_PARTS)), |formatted| TipValue::of(&formatted))
}

pub fn effect_of(raw: i64, signed: bool) -> TipValue {
    effect(&Fixed::from_ratio(i128::from(raw), parts::SCALE).map_or_else(|| Value::NotRecorded(why(NO_PARTS)), Value::known), signed)
}

fn drawn(series: Option<&State>, slot: u32) -> bool {
    let Some(table) = series.filter(|state| state.missing.is_none()).map(|state| &state.table) else { return false };
    let (Some(at), Some(value)) = (table.column(SLOT), table.column(native_politics::stability::STABILITY_COL.key)) else { return false };
    table.rows().iter().any(|row| row.cells[at].int() == Some(i64::from(slot)) && matches!(row.cells[value].value(), Some(Value::Known(_) | Value::Zero | Value::Partial { .. })))
}

struct Part {
    label: TextValue,
    id: String,
    raw: i64,
}

fn raw_of(value: &Value) -> Option<i64> {
    let fixed = known(value)?;
    let scale = u32::from(fixed.scale());
    let raw = if scale <= parts::DECIMALS { fixed.units().checked_mul(10_i128.pow(parts::DECIMALS - scale))? } else { fixed.units() / 10_i128.pow(scale - parts::DECIMALS) };
    i64::try_from(raw).ok()
}

fn measure_rows(table: &Table, slot: u32, measure: u8) -> Vec<TipRow> {
    let prefix = parts::prefix(slot, measure);
    let mut total = false;
    let mut shown = Vec::new();
    let mut remainder = None;
    for (at, row) in table.rows().iter().enumerate().filter(|(_, row)| row.key.as_str().starts_with(&prefix)) {
        let kind = int_at(table, at, parts::KIND);
        let raw = raw_of(&value_at(table, at, parts::VALUE));
        let label = text_at(table, at, dataset::NAME.key).unwrap_or_else(|| TextValue::NotRecorded(why(NO_PARTS)));
        let id = row.key.as_str()[prefix.len()..].to_owned();
        match (kind, raw) {
            (Some(parts::TOTAL), raw) => total = raw.is_some(),
            (Some(parts::REMAINDER), Some(raw)) if raw != 0 => remainder = Some(Part { label, id, raw }),
            (_, Some(raw)) if raw != 0 => shown.push(Part { label, id, raw }),
            _ => {}
        }
    }
    let mut rows = vec![TipRow::new(MEASURE_LABELS[usize::from(measure)], TipValue::Text(String::new())).strong()];
    if !total {
        rows.push(TipRow { indent: true, ..TipRow::new(part_names::TOTAL_LABEL, TipValue::NotRecorded(why(NO_PARTS))) });
        return rows;
    }
    shown.sort_by(|a, b| b.raw.unsigned_abs().cmp(&a.raw.unsigned_abs()).then_with(|| a.id.cmp(&b.id)));
    let sum = shown.iter().chain(&remainder).fold(0_i64, |sum, part| sum.wrapping_add(part.raw));
    for part in shown.iter().chain(&remainder) {
        rows.push(TipRow { indent: true, ..TipRow::new(label_text(Some(&part.label), crate::missing::DASH), effect_of(part.raw, true)) });
    }
    rows.push(TipRow { indent: true, ..TipRow::new(part_names::TOTAL_LABEL, effect_of(sum, false)).strong() });
    rows
}

fn stability(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let ask: [&dataset::Descriptor; 3] = [&STABILITY_PARTS, &dataset::countries::COUNTRIES, &native_politics::stability::STABILITY];
    let mut read = source.tables(&ask, hour).into_iter();
    let mut next = || read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()));
    let (state, countries, series) = (next()?, next(), next());
    if let Some(why_not) = &state.missing {
        return Err(why_not.to_string());
    }
    let listed = subject.split('/').next().unwrap_or(subject);
    let slots: Vec<(&str, u32)> = listed.split(',').filter(|tag| !tag.is_empty()).filter_map(|tag| slot_of(tag, countries.as_deref().ok()).map(|slot| (tag, slot))).collect();
    let labels = labels_of(countries);
    let slot = match slots.as_slice() {
        [] => return Err(BAD_SUBJECT.to_owned()),
        [(_, slot)] => *slot,
        several => {
            let shown: Vec<(&str, u32)> = several.iter().copied().filter(|(_, slot)| drawn(series.as_deref().ok(), *slot)).collect();
            match shown.as_slice() {
                [] => return Err(NOT_DRAWN.to_owned()),
                [(_, slot)] => *slot,
                many => {
                    let mut rows = vec![TipRow::new(CHOOSE_PROMPT, TipValue::Text(String::new()))];
                    rows.extend(many.iter().map(|(tag, slot)| TipRow::new(country_name(&labels, *slot), TipValue::Text((*tag).to_owned()))));
                    return Ok(Tooltip::new(STABILITY_TITLE, Some(hour), rows, NOWHERE));
                }
            }
        }
    };
    let mut rows = measure_rows(&state.table, slot, part_names::STABILITY);
    rows.extend(measure_rows(&state.table, slot, part_names::WAR_SUPPORT));
    rows.push(refused(HISTORY_LABEL, STABILITY_HISTORY));
    Ok(Tooltip::new(format!("{}: {STABILITY_TITLE}", country_name(&labels, slot)), Some(hour), rows, NOWHERE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::details::layout::value_text;
    use crate::details::reader::{Readers, run};
    use crate::details::reading::Handle;
    use app_state::Machine;
    use app_state::details::{Area, Details, DetailsEvent, Opening, Origin, Shown};
    use dashboard_base::test_fixtures::{FUEL_DIVISION_RATES, FUEL_HOURS, FUEL_TASK_FORCE_RATE, fixture_fuel_recording, fuel_read_at};

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let folder = Folder(std::env::temp_dir().join(format!("bp-drill-windows-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder.0);
        std::fs::create_dir_all(&folder.0).unwrap();
        folder
    }

    const SUBJECTS: [(&str, &str); 3] = [(FUEL, "ZZA/part0"), (FUEL, "ZZA#7:0"), (BRANCH, "7/0")];

    fn opening(endpoint: &str, subject: &str, shown: &Shown, hour: i32) -> Opening {
        Opening { endpoint: endpoint.to_owned(), subject: subject.to_owned(), title: subject.to_owned(), from: Origin::Chrome, source: None, size: SIZE, fit: Fit::Anchored, shown: shown.clone(), hour, stamp: 0, parent: None, pauses: false, playing: false }
    }

    fn values(facts: &Tooltip) -> Vec<(String, String)> {
        facts.rows.iter().map(|row| (row.label.clone(), value_text(&row.value).0)).collect()
    }

    fn value_of(facts: &Tooltip, label: &str) -> String {
        let row = facts.rows.iter().find(|row| row.label == label).unwrap_or_else(|| panic!("{label} in {:?}", values(facts)));
        value_text(&row.value).0
    }

    fn units(raw: i128, scale: i128) -> String {
        value_text(&amount(&day::exact(raw, scale))).0
    }

    fn tenths(part: i128, whole: i128) -> String {
        let t = (part * 2000 + whole) / (whole * 2);
        format!("{}.{}%", t / 10, t % 10)
    }

    fn listed_under(facts: &Tooltip, heading: &str) -> Vec<(String, String)> {
        facts.rows.iter().skip_while(|row| row.label != heading).skip(1).take_while(|row| row.indent).map(|row| (row.label.clone(), value_text(&row.value).0)).collect()
    }

    #[test]
    fn each_fuel_window_asks_its_own_reader_once_for_its_hour_and_leaves_no_interest_when_closed() {
        let folder = folder("asks");
        let path = folder.0.join("native.battleplan");
        fixture_fuel_recording(&path, dashboard_core::test_fixtures::CAMPAIGN);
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
            assert!(!std::ptr::eq(handle.live(), Arc::as_ptr(&dashboard)), "{}: the window's handle is its own", job.endpoint);
            assert_eq!(handle.counts().batches, 1, "{} {}: one batch at the hour for the first picture: a stateless chain form needs no hour before", job.endpoint, job.subject);
            assert_ne!(facts.rows[0].label, crate::missing::NOT_RECORDED, "{} {}: the window reads its country: {:?}", job.endpoint, job.subject, values(&facts));
            assert!(readers.loaded(job.id, job.ticket, Some(Arc::clone(&handle)), links));
            kept.push(handle);
        }
        assert!(reader.interest_held().len() > before.len(), "the windows' tables are the reader's interest while they are open");
        assert!(readers.follow(&details).is_empty(), "the same hour again asks nothing");
        assert!(kept.iter().all(|handle| handle.counts().batches == 1), "nothing more was read for the same hour");
        drop((jobs, kept));
        for id in details.windows().iter().map(|window| window.id).collect::<Vec<_>>() {
            let _ = details.step(DetailsEvent::Close(id));
        }
        assert!(readers.follow(&details).is_empty());
        assert_eq!(reader.interest_held(), before, "closing every window leaves no interest of theirs");
        assert!(ENDPOINTS.iter().all(|endpoint| crate::details::withheld_from_rows(false).contains(endpoint) && !crate::details::withheld_from_rows(true).contains(endpoint)), "an older-format recording offers no link to these windows");
    }

    #[test]
    fn the_fuel_windows_show_the_recorded_day_by_the_old_windows_rules_at_every_hour() {
        let folder = folder("figures");
        let path = folder.0.join("native.battleplan");
        fixture_fuel_recording(&path, dashboard_core::test_fixtures::CAMPAIGN);
        let opened = crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
        let window = Handle::over(&opened.native.live(opened.recording.branches[0].id).unwrap());
        let (q, g) = (day::QUANTITY, day::GAIN);
        let burned = 98_304 * g;
        let dash = crate::missing::DASH.to_owned();
        let accounted = [GAINED_LABEL, BURNED_LABEL, NET_LABEL, CONVERSION_LABEL, "Land forces", "TOPBAR_AIR", "FUEL_DAILY_GAIN_FROM_STATES"];
        let (mut kept, mut left) = (0, 0);
        let daily = |rate: i64| i128::from(rate) * 24;
        let army: Vec<i128> = FUEL_DIVISION_RATES.iter().map(|&rate| daily(rate)).collect();
        let (native_army, positive_army, navy) = (army.iter().sum::<i128>(), army.iter().map(|&day| day.max(0)).sum::<i128>(), daily(FUEL_TASK_FORCE_RATE));
        for hour in 0..FUEL_HOURS {
            let day_read = fuel_read_at(hour);
            let d = i128::from(day_read / 24);
            let facts = read(&window, FUEL, "ZZA/part0", hour).unwrap();
            assert_eq!(facts.title, "Zedland fuel");
            assert_eq!(values(&read(&window, FUEL, "ZZA#7:0", hour).unwrap()), values(&facts), "a line of a several-country chart opens the same window");
            assert_eq!(value_of(&facts, FUEL_LABEL), units(32_768 * (50 + d), q), "hour {hour}");
            assert_eq!(value_of(&facts, CAPACITY_LABEL), units(32_768 * 200, q));
            assert_eq!(value_of(&facts, FULL_LABEL), tenths(50 + d, 200));
            assert_eq!(listed_under(&facts, &format!("Land forces {RECIPIENTS}")), [("First Army".to_owned(), units(100_000, g)), ("zz_raw_army".to_owned(), units(50_000, g))], "the army's recipients, most first; a name with no entry shows its key");
            assert_eq!(listed_under(&facts, &format!("TOPBAR_AIR {RECIPIENTS}")), [(dash.clone(), units(50_000, g))], "a recipient whose name was not recorded is a dash");
            assert_eq!(value_of(&facts, DAY_LABEL), widget_data::date::format_date_time(day_read), "the window names the last day read at or before hour {hour}");
            assert_eq!(listed_under(&facts, DEMAND_LABEL).into_iter().map(|(_, value)| value).collect::<Vec<_>>(), [units(native_army, g), units(0, g), units(navy, g)], "each family's demand per day is its units' recorded rates over 24 hours");
            assert!(matches!(&facts.rows.last().unwrap().value, TipValue::NotApplicable(name) if name.as_str() == HISTORY), "the history is refused by name");
            if value_of(&facts, GAINED_LABEL) == dash {
                assert!(accounted.iter().all(|label| value_of(&facts, label) == dash), "a day left out shows every figure as a dash at hour {hour}: {:?}", values(&facts));
                assert!(day_read < 23, "only a day whose 24 hours begin before the recording is left out here (hour {hour}, read {day_read})");
                left += 1;
            } else {
                let gained = 200_000 + d * 1_000;
                assert_eq!(value_of(&facts, GAINED_LABEL), units(gained, g));
                assert_eq!(value_of(&facts, BURNED_LABEL), units(98_304, q));
                assert_eq!(value_of(&facts, NET_LABEL), units(65_536 + d * 327 - 98_304, q), "own gain quantity less burned");
                let base = format!("{} ({})", units(100_000 + d * 1_000, g), tenths(100_000 + d * 1_000, gained));
                assert!(values(&facts).iter().any(|(label, value)| label.starts_with("Base gain") && *value == base), "the base gain with its share, named by the recording: {:?}", values(&facts));
                assert_eq!(value_of(&facts, "FUEL_DAILY_GAIN_FROM_STATES"), format!("{} ({})", units(60_000, g), tenths(60_000, gained)), "a line with no localisation entry shows its key");
                assert_eq!(value_of(&facts, "FUEL_DAILY_REQUIRED_FROM_LEND_LEASE"), format!("{} ({})", units(4_096, q), tenths(4_096 * g, burned)));
                assert_eq!(value_of(&facts, OTHER_LABEL), format!("{} ({})", units(8_192, q), tenths(8_192 * g, burned)), "other cost less lend-lease sent and flat cost");
                let conversion = burned - 16_384 * g - 200_000 * q;
                assert_eq!(value_of(&facts, CONVERSION_LABEL), format!("{} ({})", units(conversion, g * q), tenths(conversion, burned)));
                assert_eq!(value_of(&facts, "Land forces"), format!("{} ({})", units(150_000, g), tenths(150_000 * q, burned)));
                assert_eq!(value_of(&facts, "TOPBAR_AIR"), format!("{} ({})", units(50_000, g), tenths(50_000 * q, burned)));
                assert_eq!(value_of(&facts, "FUEL_DAILY_GAIN_FROM_OIL"), format!("{} ({})", units(40_000, g), tenths(40_000, gained)));
                assert_eq!(value_of(&facts, "FUEL_DAILY_GAIN_FROM_OTHER"), format!("{} ({})", units(0, g), tenths(0, gained)));
                assert_eq!(value_of(&facts, "FUEL_DAILY_GAIN_FROM_LEND_LEASE"), units(8_192, q), "lend-lease received stands apart from the own gain");
                assert_eq!(value_of(&facts, "FUEL_DAILY_REQUIRED_FROM_OTHER"), format!("{} ({})", units(4_096, q), tenths(4_096 * g, burned)));
                assert_eq!(value_of(&facts, "TOPBAR_NAVY"), format!("{} ({})", units(0, g), tenths(0, burned)));
                assert!(day_read >= 23,"a day is kept once its 24 hours lie inside the recording (hour {hour}, read {day_read})");
                kept += 1;
            }

            let branch = read(&window, BRANCH, "7/0", hour).unwrap();
            assert_eq!(values(&branch), values(&read(&window, BRANCH, "ZZA/part0", hour).unwrap()), "a point of the branch chart opens the bar's window");
            assert_eq!(branch.title, "Zedland · Land forces fuel");
            assert_eq!(value_of(&branch, REQUESTED_LABEL), units(200_000 * 24, g), "the hourly request over 24 hours, as the game shows it a day");
            assert_eq!(value_of(&branch, RECEIVED_LABEL), units(150_000 * 24, g));
            assert_eq!(value_of(&branch, SHARE_LABEL), "75.00%", "received over requested by the dataset's rule");
            assert_eq!(value_of(&branch, DEMAND_LABEL), units(native_army, g));
            assert_eq!(value_of(&branch, KNOWN_LABEL), units(native_army, g), "known demand sums the units whose rate is recorded");
            assert_eq!(value_of(&branch, POSITIVE_LABEL), units(positive_army, g), "positive demand leaves out units that give fuel back");
            assert_eq!(branch.rows.iter().filter(|row| row.indent).map(|row| row.label.as_str()).collect::<Vec<_>>(), ["First Army", "zz_raw_army"]);
            assert_eq!(value_of(&read(&window, BRANCH, "7/3", hour).unwrap_or_else(|why| crate::details::reader::missing("", hour, &why)), crate::missing::NOT_RECORDED), dash, "a branch the recording does not hold is not recorded once");
        }
        let seen: Vec<(i32, Option<i64>, Option<i64>, String)> = [0, 17, 23, 40, 41, 47, 65, 71]
            .into_iter()
            .map(|hour| {
                let state = window.read(&[FUEL_DAY.instance(FUEL_DAY.defaults())], hour).remove(0).expect("the fuel query at the hour");
                let row = state.table.position(&day::country_key(7));
                (hour, row.and_then(|row| int_at(&state.table, row, day::LEFT_OUT)), row.and_then(|row| int_at(&state.table, row, day::READ_HOUR)), format!("{:?}", state.population.refused))
            })
            .collect();
        assert!(kept > 0 && left > 0, "the campaign holds kept days and days left out ({kept} kept, {left} left out; hour, left out, day read: {seen:?})");
        assert_eq!(read(&window, FUEL, "ZZQ/part0", 12).unwrap_err(), BAD_SUBJECT, "a country the recording does not hold opens nothing");
        println!("FUEL WINDOWS: {kept} hours with a kept day, {left} with the day left out");
    }

    fn stability_window(name: &str) -> (Folder, crate::native::Opened) {
        let folder = folder(name);
        let path = folder.0.join("native.battleplan");
        dashboard_base::test_fixtures::fixture_stability_recording(&path, dashboard_core::test_fixtures::CAMPAIGN);
        let opened = crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
        (folder, opened)
    }

    const CHOOSER: &str = "ZZA,ZZB/ZZA#7:0";

    #[test]
    fn the_stability_drill_and_its_chooser_ask_their_own_reader_once_and_leave_no_interest_when_closed() {
        let (_folder, opened) = stability_window("stability-asks");
        let (native, recording) = (&opened.native, &opened.recording);
        let branch = recording.branches[0].id;
        let dashboard = native.live(branch).unwrap();
        let reader = native.reader().clone();
        let before = reader.interest_held();
        let shown = Shown { recording: recording.id.clone(), revision: recording.revision.clone(), branch };
        let mut details = Details::default();
        let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
        let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
        for subject in ["ZZA/part0", CHOOSER] {
            let _ = details.step(DetailsEvent::Open(opening(STABILITY, subject, &shown, 12)));
        }
        let mut readers = Readers::default();
        let jobs = readers.follow(&details);
        assert_eq!(jobs.len(), 2, "the drill and the chooser each ask for their first picture");
        let mut kept = Vec::new();
        for job in &jobs {
            let (handle, facts, links) = run(job, || Ok(Arc::clone(&dashboard)));
            let handle = handle.expect("the window holds a handle on the reader");
            assert!(!std::ptr::eq(handle.live(), Arc::as_ptr(&dashboard)), "{}: the window's handle is its own", job.subject);
            assert_eq!(handle.counts().batches, 1, "{}: one batch at the hour for the first picture: a stateless chain form needs no hour before", job.subject);
            assert_ne!(facts.rows[0].label, crate::missing::NOT_RECORDED, "{}: the window reads its country: {:?}", job.subject, values(&facts));
            if job.subject == CHOOSER {
                let chosen = pick(STABILITY, &facts, 2).expect("a chooser row opens its country's drill");
                assert_eq!((chosen.endpoint.0.as_ref(), chosen.subject.0.as_ref(), chosen.hour), (STABILITY, "ZZB", Some(12)), "the second drawn country, at the mark's hour");
                assert!(pick(STABILITY, &facts, 0).is_none(), "the prompt opens nothing");
            } else {
                assert!(pick(STABILITY, &facts, 1).is_none(), "a drill's rows open nothing");
            }
            assert!(readers.loaded(job.id, job.ticket, Some(Arc::clone(&handle)), links));
            kept.push(handle);
        }
        assert!(reader.interest_held().len() > before.len(), "the windows' tables are the reader's interest while they are open");
        assert!(readers.follow(&details).is_empty(), "the same hour again asks nothing");
        assert!(kept.iter().all(|handle| handle.counts().batches == 1), "nothing more was read for the same hour");
        drop((jobs, kept));
        for id in details.windows().iter().map(|window| window.id).collect::<Vec<_>>() {
            let _ = details.step(DetailsEvent::Close(id));
        }
        assert!(readers.follow(&details).is_empty());
        assert_eq!(reader.interest_held(), before, "closing every window leaves no interest of theirs");
        assert!(crate::details::withheld_from_rows(false).contains(&STABILITY) && !crate::details::withheld_from_rows(true).contains(&STABILITY), "an older-format recording offers no link to the drill");
    }

    fn expected_parts(country: u32, hour: i32) -> Vec<(String, String)> {
        use dashboard_base::test_fixtures::{STABILITY_COUNTRIES, stability_inputs, stability_read_at};
        use replay_data::rows::CountryStabilityLineRow as L;
        let offset = STABILITY_COUNTRIES.iter().find(|(id, _)| *id == country).unwrap().1;
        let (row, lines) = stability_inputs(country, stability_read_at(offset, hour));
        let named = |line: &L| -> String {
            match (line.kind, line.identity.as_slice()) {
                (L::IDEA, b"zz_spirit_calm") => "Calm Minds".into(),
                (L::IDEA, b"zz_law_drill") => "zz_law_drill".into(),
                (L::ADVISOR, _) => "Ada Vane".into(),
                (L::COUNTRY_LEADER, _) => "Country leader: zz_leader_script".into(),
                (L::IDEOLOGY, _) => "Ideology: Calm Way".into(),
                (L::STATIC, identity) => String::from_utf8_lossy(identity).into_owned(),
                (L::UNPAIRED, _) => String::from_utf8_lossy(&line.text).into_owned(),
                other => panic!("no expected name for {other:?}"),
            }
        };
        let figure = |raw: i64, signed: bool| value_text(&effect_of(raw, signed)).0;
        let mut out = Vec::new();
        let measures = [(replay_data::country_stability::stability(&row), "stabilityFactor", 0_usize), (replay_data::country_stability::war_support(&row), "warSupportFactor", 5)];
        for (measure, (terms, lines_term, key)) in measures.into_iter().enumerate() {
            out.push((MEASURE_LABELS[measure].to_owned(), String::new()));
            let mut parts: Vec<(String, i64)> = Vec::new();
            let mut remainder = 0;
            for (name, raw) in &terms.terms {
                let raw = raw.expect("every term is recorded");
                if *name == lines_term {
                    let lined: Vec<&L> = lines.iter().filter(|line| line.key as usize == key && line.value != 0).collect();
                    parts.extend(lined.iter().map(|line| (named(line), line.value)));
                    remainder = row.totals()[key].unwrap() - lined.iter().map(|line| line.value).sum::<i64>();
                } else if raw != 0 {
                    assert_eq!(*name, "base", "the campaign's only other term is the base value");
                    parts.push(("Base value".to_owned(), raw));
                }
            }
            let clamp = terms.value.unwrap() - terms.unclamped.unwrap();
            if clamp != 0 {
                parts.push(("Limited to the allowed range".to_owned(), clamp));
            }
            parts.sort_by_key(|(_, raw)| std::cmp::Reverse(raw.unsigned_abs()));
            if remainder != 0 {
                parts.push(("Other".to_owned(), remainder));
            }
            let total: i64 = parts.iter().map(|(_, raw)| raw).sum();
            assert_eq!(total, terms.value.unwrap(), "the parts add up to the displayed value");
            out.extend(parts.into_iter().map(|(name, raw)| (name, figure(raw, true))));
            out.push(("Total".to_owned(), figure(total, false)));
        }
        out.push((HISTORY_LABEL.to_owned(), value_text(&TipValue::NotApplicable(why(STABILITY_HISTORY))).0));
        out
    }

    #[test]
    fn the_stability_drill_names_every_part_by_the_old_rule_and_shows_its_recorded_effect_at_every_hour() {
        let (_folder, opened) = stability_window("stability-figures");
        let (native, recording) = (&opened.native, &opened.recording);
        let window = Handle::over(&native.live(recording.branches[0].id).unwrap());
        let mut changes = 0;
        let mut last = Vec::new();
        for hour in 0..dashboard_base::test_fixtures::STABILITY_HOURS {
            let facts = read(&window, STABILITY, "ZZA/part0", hour).unwrap();
            assert_eq!(facts.title, format!("Zedland: {STABILITY_TITLE}"));
            assert_eq!(values(&facts), expected_parts(701, hour), "Zedland at hour {hour}");
            changes += usize::from(!last.is_empty() && last != values(&facts));
            last = values(&facts);
            let bexmark = read(&window, STABILITY, "ZZB", hour).unwrap();
            assert_eq!(values(&bexmark), expected_parts(801, hour), "Bexmark at hour {hour}: the clamp is a part");
            let chooser = read(&window, STABILITY, CHOOSER, hour).unwrap();
            assert_eq!(chooser.title, STABILITY_TITLE);
            assert_eq!(values(&chooser), [(CHOOSE_PROMPT.to_owned(), String::new()), ("Zedland".to_owned(), "ZZA".to_owned()), ("Bexmark".to_owned(), "ZZB".to_owned())], "the chooser lists the countries drawn at hour {hour}");
            let chosen = pick(STABILITY, &chooser, 1).unwrap();
            assert_eq!(values(&read(&window, STABILITY, &chosen.subject.0, hour).unwrap()), values(&facts), "choosing a country opens its drill at the same hour");
        }
        assert!(changes > 0, "the parts change at the country's reads");
        assert_eq!(read(&window, STABILITY, "ZZQ", 12).unwrap_err(), BAD_SUBJECT, "a country the recording does not hold opens nothing");
        println!("STABILITY DRILL: {} hours, {changes} changes of Zedland's parts", dashboard_base::test_fixtures::STABILITY_HOURS);
    }
}
