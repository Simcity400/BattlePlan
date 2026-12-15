use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::State;
use dataset::stream_replay::Run;
use views::series::Labels;
use widget_data::date::format_date_time;
use widget_data::model::{Cell, RowKey, Table};
use widget_data::tooltip::{TipRow, TipValue, Tooltip};
use widget_data::{Format, Value};

use super::reader::{BAD_SUBJECT, NO_ROW, NOWHERE, Source, heading, indented, labels_of, refused, shown, text_of, text_of_tip, why};
use crate::missing::BLANK_VALUE;

pub const FACTION: &str = native_wars::faction_timeline::DETAIL;

pub const LOGO: &str = "faction: the faction's logo is read by no dataset";
pub const BY_HOUR: &str = "contributor: contribution by hour is read by no dataset; wars.contributions answers one hour at a time";
pub const ARMIES: &str = "army losses: each army's and army group's losses are held in the recorded combat log and read by no dataset";
pub const EQUIPMENT: &str = "army losses: equipment lost by design and type is held in the recorded combat log and read by no dataset";

pub const STATUS: &str = "Status";
pub const ACTIVE: &str = "Active";
pub const DISSOLVED: &str = "Dissolved";
pub const FOUNDED: &str = "Founded";
pub const LEADER: &str = "Leader";
pub const MEMBERS: &str = "Members";
pub const NAMES: &str = "Names";
pub const GOALS: &str = "Goals";
pub const COMPLETED: &str = "Completed Goals";
pub const MANIFEST_LABEL: &str = "Manifest";
pub const RESOURCES: &str = "Pooled Resources";
pub const NONE_POOLED: &str = "None";
pub const LOGO_LABEL: &str = "Logo";
pub const WAR: &str = "War";
pub const SIDE: &str = "Side";
pub const ONGOING: &str = "Ongoing";
pub const ENDED: &str = "Ended";
pub const AS_OF: &str = "As of";
pub const LEFT: &str = "Left";
pub const CAPITULATED: &str = "Capitulated";
pub const MONTH: &str = "Month";
pub const TOTAL: &str = "Total";

const NO_RUNS: &str = "no membership of this faction is recorded up to this hour";
const NO_MANIFEST_ROW: &str = "no manifest of this faction is recorded at this hour";
const BEFORE: &str = "it began before the recorded hours";
const UNSEEN: &str = "it ended inside a recording gap";
const FOUNDED_BEFORE: &str = "it was founded before the recording began, on a date the game does not keep";

fn date(hour: i32) -> TipValue {
    TipValue::Text(format_date_time(hour))
}

fn begun(run: &Run) -> TipValue {
    if run.held_before { TipValue::NotRecorded(why(BEFORE)) } else { date(run.start) }
}

fn ended(run: &Run) -> TipValue {
    match run.end {
        Some(_) if run.unseen => TipValue::NotRecorded(why(UNSEEN)),
        Some(end) => date(end),
        None => TipValue::NotApplicable(dataset::rows::label(ONGOING)),
    }
}

fn span_text(first: &Run, last: &Run) -> String {
    let (from, _) = begun(first).printed();
    let until = last.end.map(|_| ended(last).printed().0).unwrap_or_default();
    match (from.is_empty(), until.is_empty(), last.end.is_some()) {
        (false, true, false) => format!("Since {from}"),
        (false, true, true) => format!("From {from}"),
        (false, false, _) => format!("{from} \u{2013} {until}"),
        (true, false, _) => format!("Until {until}"),
        _ => String::new(),
    }
}

fn named(labels: &Labels, slot: u64) -> TipRow {
    let (name, _, art) = labels.who(slot);
    TipRow::new(text_of_tip(&shown(&Cell::Text(name), &Format::Integer, None)), TipValue::Text(String::new())).art(art)
}

fn cell_of<'t>(table: &'t Table, row: usize, key: &str) -> Option<&'t Cell> {
    table.column(key).map(|at| &table.rows()[row].cells[at])
}

fn text_at(table: &Table, row: usize, key: &str) -> Option<String> {
    cell_of(table, row, key).and_then(text_of)
}

fn whole(cell: Option<&Cell>) -> Option<i64> {
    match cell? {
        Cell::Int(n) => Some(*n),
        Cell::Value(value) => value.measured().and_then(|fixed| i64::try_from(fixed.trunc()).ok()),
        _ => None,
    }
}

fn usable(state: Result<Arc<State>, String>) -> Result<Arc<State>, String> {
    let state = state?;
    match &state.missing {
        Some(why_not) => Err(why_not.to_string()),
        None => Ok(state),
    }
}

pub fn faction(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    use native_wars::faction_goals::{FACTION_GOALS, PROGRESS, STATE, TERM};
    use native_wars::faction_pools::{AMOUNT, FACTION_POOLS, POOL, RESOURCE_POOL};
    use native_wars::factions::{FACTION as OF_FACTION, FACTION_NAMES, SINCE};
    let id: u64 = subject.strip_prefix("faction#").and_then(|id| id.parse().ok()).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let ask: [&dataset::Descriptor; 4] = [&FACTION_NAMES, &FACTION_GOALS, &FACTION_POOLS, &dataset::countries::COUNTRIES];
    let mut read = source.tables(&ask, hour).into_iter();
    let mut next = || read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()));
    let (names, goals, pools, countries) = (usable(next()), usable(next()), usable(next()), next());
    let labels = labels_of(countries);
    let runs = source.spans(&native_wars::faction_history::FACTION_HISTORY, hour).map(|runs| runs.into_iter().filter(|run| run.lane == id).collect::<Vec<Run>>());

    let title = match &names {
        Ok(state) => state.table.position(&RowKey::new(subject)).and_then(|row| cell_of(&state.table, row, dataset::NAME.key)).map_or_else(|| BLANK_VALUE.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None))),
        Err(_) => BLANK_VALUE.to_owned(),
    };
    let mut rows = Vec::new();
    match &runs {
        Err(why_not) => rows.push(TipRow::new(STATUS, TipValue::NotRecorded(why(why_not)))),
        Ok(runs) if runs.is_empty() => rows.push(TipRow::new(STATUS, TipValue::NotRecorded(why(NO_RUNS)))),
        Ok(runs) => {
            let active = runs.iter().any(|run| run.end.is_none());
            rows.push(TipRow::new(STATUS, TipValue::Text(if active { ACTIVE } else { DISSOLVED }.to_owned())));
            if let Some(first) = runs.iter().min_by_key(|run| (run.start, !run.held_before)) {
                let founded = if first.held_before { TipValue::NotRecorded(why(FOUNDED_BEFORE)) } else { begun(first) };
                rows.push(TipRow::new(FOUNDED, founded));
            }
            if !active && let Some(last) = runs.iter().max_by_key(|run| run.end) {
                rows.push(TipRow::new(DISSOLVED, ended(last)));
            }
            let leader = runs.iter().filter(|run| run.id == 1).max_by_key(|run| (run.end.is_none(), run.end, run.start));
            rows.push(match leader {
                Some(run) => {
                    let row = named(&labels, run.key);
                    TipRow::new(LEADER, TipValue::Text(row.label)).art(row.art)
                }
                None => TipRow::new(LEADER, TipValue::NotRecorded(why(NO_RUNS))),
            });
            let mut members: BTreeMap<u64, Vec<&Run>> = BTreeMap::new();
            for run in runs {
                members.entry(run.key).or_default().push(run);
            }
            let mut ordered: Vec<(u64, &Run, &Run)> = members
                .into_iter()
                .filter_map(|(slot, mut spans)| {
                    spans.sort_by_key(|run| run.start);
                    Some((slot, *spans.first()?, *spans.iter().max_by_key(|run| run.end.map_or(i64::MAX, i64::from))?))
                })
                .collect();
            ordered.sort_by_key(|(slot, first, _)| (first.start, *slot));
            rows.push(heading(MEMBERS));
            for (slot, first, last) in ordered {
                rows.push(indented(TipRow { value: TipValue::Text(span_text(first, last)), ..named(&labels, slot) }));
            }
        }
    }

    match &names {
        Ok(state) => {
            let prefix = format!("{subject}/at/");
            let mut runs: Vec<(i64, String)> = state
                .table
                .rows()
                .iter()
                .enumerate()
                .filter(|(_, row)| row.key.as_str().starts_with(&prefix))
                .map(|(at, _)| (whole(cell_of(&state.table, at, SINCE.key)).unwrap_or(i64::MIN), cell_of(&state.table, at, dataset::NAME.key).map_or_else(|| BLANK_VALUE.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)))))
                .collect();
            runs.sort();
            if !runs.is_empty() {
                rows.push(heading(NAMES));
                for (since, name) in runs {
                    let since = i32::try_from(since).map_or_else(|_| TipValue::NotRecorded(why(BEFORE)), date);
                    rows.push(indented(TipRow::new(name, since)));
                }
            }
        }
        Err(why_not) => rows.push(TipRow::new(NAMES, TipValue::NotRecorded(why(why_not)))),
    }

    match &goals {
        Ok(state) => {
            let table = &state.table;
            let ours: Vec<usize> = (0..table.len()).filter(|&row| text_at(table, row, OF_FACTION.key).as_deref() == Some(subject)).collect();
            let mut terms: BTreeMap<String, Vec<TipRow>> = BTreeMap::new();
            for &row in ours.iter().filter(|&&row| table.rows()[row].key.as_str().contains("/held#")) {
                let name = cell_of(table, row, dataset::NAME.key).map_or_else(|| BLANK_VALUE.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)));
                let progress = cell_of(table, row, PROGRESS.key).filter(|cell| cell.value().and_then(Value::measured).is_some());
                let value = match progress {
                    Some(cell) => shown(cell, &table.columns()[table.column(PROGRESS.key).unwrap_or(0)].format, PROGRESS.unit),
                    None => cell_of(table, row, STATE.key).map_or_else(|| TipValue::NotRecorded(why(NO_ROW)), |cell| shown(cell, &Format::Integer, None)),
                };
                let art = cell_of(table, row, dataset::ART.key).and_then(Cell::art).cloned();
                let term = text_at(table, row, TERM.key).unwrap_or_default();
                terms.entry(term).or_default().push(indented(TipRow::new(name, value).art(art)));
            }
            rows.push(heading(GOALS));
            for (term, goals) in terms {
                rows.push(indented(TipRow::new(term, TipValue::Text(String::new())).strong()));
                rows.extend(goals);
            }
            let completed = ours.iter().filter(|&&row| table.rows()[row].key.as_str().contains("/completed#")).count();
            rows.push(TipRow::new(COMPLETED, TipValue::Figure(completed.to_string())));
        }
        Err(why_not) => rows.push(TipRow::new(GOALS, TipValue::NotRecorded(why(why_not)))),
    }
    rows.push(match &goals {
        Ok(state) => match state.table.position(&RowKey::new(format!("{subject}/manifest"))).and_then(|row| cell_of(&state.table, row, dataset::NAME.key).map(|cell| (row, cell))) {
            Some((row, cell)) => TipRow::new(MANIFEST_LABEL, shown(cell, &Format::Integer, None)).art(cell_of(&state.table, row, dataset::ART.key).and_then(Cell::art).cloned()),
            None => TipRow::new(MANIFEST_LABEL, TipValue::NotRecorded(why(NO_MANIFEST_ROW))),
        },
        Err(why_not) => TipRow::new(MANIFEST_LABEL, TipValue::NotRecorded(why(why_not))),
    });

    match &pools {
        Ok(state) => {
            let table = &state.table;
            let status = table.position(&RowKey::new(format!("pool/{RESOURCE_POOL}")));
            let held: Vec<usize> = (0..table.len()).filter(|&row| text_at(table, row, OF_FACTION.key).as_deref() == Some(subject) && text_at(table, row, POOL.key).as_deref() == Some(RESOURCE_POOL)).collect();
            let amount_format = table.column(AMOUNT.key).map_or(Format::Integer, |at| table.columns()[at].format.clone());
            match status {
                Some(row) => rows.push(TipRow::new(RESOURCES, cell_of(table, row, AMOUNT.key).map_or_else(|| TipValue::NotRecorded(why(NO_ROW)), |cell| shown(cell, &amount_format, None)))),
                None if held.is_empty() => rows.push(TipRow::new(RESOURCES, TipValue::Text(NONE_POOLED.to_owned()))),
                None => {
                    rows.push(heading(RESOURCES));
                    for row in held {
                        let name = cell_of(table, row, dataset::NAME.key).map_or_else(|| BLANK_VALUE.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)));
                        let value = cell_of(table, row, AMOUNT.key).map_or_else(|| TipValue::NotRecorded(why(NO_ROW)), |cell| shown(cell, &amount_format, None));
                        rows.push(indented(TipRow::new(name, value).art(cell_of(table, row, dataset::ART.key).and_then(Cell::art).cloned())));
                    }
                }
            }
        }
        Err(why_not) => rows.push(TipRow::new(RESOURCES, TipValue::NotRecorded(why(why_not)))),
    }
    rows.push(refused(LOGO_LABEL, LOGO));
    Ok(Tooltip::new(title, Some(hour), rows, NOWHERE))
}
