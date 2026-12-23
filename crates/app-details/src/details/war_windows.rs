use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::State;
use dataset::stream_replay::Run;
use views::series::Labels;
use widget_data::date::{format_date_range, format_day};
use widget_data::format::grouped;
use widget_data::model::{Cell, RowKey, Table};
use widget_data::tooltip::{Of, TipRow, TipValue, Tooltip};
use widget_data::{Format, Value};

use super::reader::{BAD_SUBJECT, NO_ROW, NOWHERE, Source, heading, indented, labels_of, shown, text_of, text_of_tip};
use crate::missing::BLANK_VALUE;

pub const FACTION: &str = dataset::factions::DETAIL;

pub const FOUNDED: &str = "Founded";
pub(crate) const DISSOLVED: &str = "Dissolved";
pub const LEADER: &str = "Leader";
pub const MANIFEST_LABEL: &str = "Manifest";
pub const MEMBERS: &str = "Members";
pub const FORMER_MEMBERS: &str = "Former Members";
pub const NAMES: &str = "Names";
pub const GOALS: &str = "Goals";
pub const RESOURCES: &str = "Pooled Resources";

const NO_RUNS: &str = "no membership of this faction is recorded up to this hour";
const UNSEEN: &str = "the recording does not show when this faction ended";
const NO_MANIFEST_ROW: &str = "no manifest of this faction is recorded at this hour";

struct Pursued {
    held: bool,
    name: String,
    term: String,
    state: String,
    progress: Option<String>,
    art: Option<widget_data::art::Art>,
}

fn skip(label: &str, why: &str) {
    crate::missing::met(label, why, None);
}

fn day(hour: i32) -> TipValue {
    TipValue::Text(format_day(hour))
}

fn begun(run: &Run) -> String {
    if run.held_before { format!("Before {}", format_day(run.start)) } else { format_day(run.start) }
}

fn span_text(first: &Run, last: &Run) -> String {
    match last.end {
        None if first.held_before => begun(first),
        None => format!("Since {}", begun(first)),
        Some(_) if last.unseen && first.held_before => String::new(),
        Some(_) if last.unseen => format!("From {}", begun(first)),
        Some(end) if first.held_before => format!("Until {}", format_day(end)),
        Some(end) => format_date_range(first.start, end),
    }
}

fn counted(label: &str, count: usize) -> TipRow {
    heading(label).aside(Of::sub(), grouped(count as u64))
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
    use dataset::factions::{
        AMOUNT, FACTION as OF_FACTION, FACTION_GOALS, FACTION_HISTORY, FACTION_NAMES,
        FACTION_POOLS, POOL, PROGRESS, RESOURCE_POOL, SINCE, STATE, TERM,
    };
    let id: u64 = subject.strip_prefix("faction#").and_then(|id| id.parse().ok()).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let ask: [&dataset::Descriptor; 4] = [&FACTION_NAMES, &FACTION_GOALS, &FACTION_POOLS, &dataset::countries::COUNTRIES];
    let mut read = source.tables(&ask, hour).into_iter();
    let mut next = || read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()));
    let (names, goals, pools, countries) = (usable(next()), usable(next()), usable(next()), next());
    let labels = labels_of(countries);
    let runs = source.spans(&FACTION_HISTORY, hour).map(|runs| runs.into_iter().filter(|run| run.lane == id).collect::<Vec<Run>>());

    let title = match &names {
        Ok(state) => state.table.position(&RowKey::new(subject)).and_then(|row| cell_of(&state.table, row, dataset::NAME.key)).map_or_else(|| BLANK_VALUE.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None))),
        Err(_) => BLANK_VALUE.to_owned(),
    };
    let mut rows = Vec::new();
    let mut art = None;
    let mut members = Vec::new();
    match &runs {
        Err(why_not) => skip(MEMBERS, why_not),
        Ok(runs) if runs.is_empty() => skip(MEMBERS, NO_RUNS),
        Ok(runs) => {
            if let Some(run) = runs.iter().filter(|run| run.id == 1).max_by_key(|run| (run.end.is_none(), run.end, run.start)) {
                let leader = named(&labels, run.key);
                art = leader.art.clone();
                rows.push(TipRow::new(LEADER, TipValue::Text(leader.label)).art(leader.art));
            }
            if let Some(first) = runs.iter().min_by_key(|run| (run.start, !run.held_before)) {
                rows.push(TipRow::new(FOUNDED, TipValue::Text(begun(first))));
            }
            if runs.iter().all(|run| run.end.is_some())
                && let Some(last) = runs.iter().max_by_key(|run| run.end)
            {
                match last.end {
                    Some(end) if !last.unseen => rows.push(TipRow::new(DISSOLVED, day(end))),
                    end => crate::missing::met(DISSOLVED, UNSEEN, end),
                }
            }
            let mut held: BTreeMap<u64, Vec<&Run>> = BTreeMap::new();
            for run in runs {
                held.entry(run.key).or_default().push(run);
            }
            let mut ordered: Vec<(u64, &Run, &Run)> = held
                .into_iter()
                .filter_map(|(slot, mut spans)| {
                    spans.sort_by_key(|run| run.start);
                    Some((slot, *spans.first()?, *spans.iter().max_by_key(|run| run.end.map_or(i64::MAX, i64::from))?))
                })
                .collect();
            ordered.sort_by_key(|(slot, first, _)| (first.start, !first.held_before, *slot));
            let (current, former): (Vec<_>, Vec<_>) = ordered.into_iter().partition(|(_, _, last)| last.end.is_none());
            for (label, group) in [(MEMBERS, current), (FORMER_MEMBERS, former)] {
                if !group.is_empty() {
                    members.push(counted(label, group.len()));
                    members.extend(group.into_iter().map(|(slot, first, last)| indented(TipRow { value: TipValue::Text(span_text(first, last)), ..named(&labels, slot) })));
                }
            }
        }
    }
    let pursued = |state: &State| -> Vec<Pursued> {
        let table = &state.table;
        let format = table.column(PROGRESS.key).map_or(Format::Integer, |at| table.columns()[at].format.clone());
        let manifest = format!("{subject}/manifest");
        let ours = (0..table.len()).filter(|&row| text_at(table, row, OF_FACTION.key).as_deref() == Some(subject) && table.rows()[row].key.as_str() != manifest);
        ours.map(|row| Pursued {
            held: table.rows()[row].key.as_str().contains("/held#"),
            name: text_at(table, row, dataset::NAME.key).unwrap_or_default(),
            term: text_at(table, row, TERM.key).unwrap_or_default(),
            state: text_at(table, row, STATE.key).unwrap_or_default(),
            progress: cell_of(table, row, PROGRESS.key).filter(|cell| cell.value().and_then(Value::measured).is_some()).map(|cell| text_of_tip(&shown(cell, &format, PROGRESS.unit))),
            art: cell_of(table, row, dataset::ART.key).and_then(Cell::art).cloned(),
        })
        .collect()
    };
    let mut goals = match &goals {
        Ok(state) => {
            let mut goals = pursued(state);
            match state.table.position(&RowKey::new(format!("{subject}/manifest"))).and_then(|row| Some((row, text_at(&state.table, row, dataset::NAME.key)?))) {
                Some((row, name)) => {
                    let own = goals.iter().position(|goal| goal.held && goal.term.is_empty() && goal.name == name).map(|at| goals.remove(at));
                    let said = own.and_then(|goal| goal.progress).map_or_else(|| name.clone(), |progress| format!("{name} \u{b7} {progress}"));
                    rows.push(TipRow::new(MANIFEST_LABEL, TipValue::Text(said)).art(cell_of(&state.table, row, dataset::ART.key).and_then(Cell::art).cloned()));
                }
                None => skip(MANIFEST_LABEL, NO_MANIFEST_ROW),
            }
            goals
        }
        Err(why_not) => {
            skip(GOALS, why_not);
            Vec::new()
        }
    };
    goals.sort_by_key(|goal| !goal.held);
    rows.extend(members);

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
            if runs.len() > 1 {
                rows.push(heading(NAMES));
                for (since, name) in runs {
                    let since = i32::try_from(since).map_or_else(|_| TipValue::NotRecorded, day);
                    rows.push(indented(TipRow::new(name, since)));
                }
            }
        }
        Err(why_not) => skip(NAMES, why_not),
    }

    if !goals.is_empty() {
        let mut states: Vec<(&str, usize)> = Vec::new();
        for goal in goals.iter().filter(|goal| !goal.state.is_empty()) {
            match states.iter_mut().find(|(state, _)| *state == goal.state) {
                Some((_, count)) => *count += 1,
                None => states.push((&goal.state, 1)),
            }
        }
        rows.push(heading(GOALS).aside(Of::sub(), states.iter().map(|(state, count)| format!("{} {state}", grouped(*count as u64))).collect::<Vec<_>>().join(" \u{b7} ")));
    }
    rows.extend(goals.into_iter().filter(|goal| goal.held).map(|goal| {
        let said: Vec<String> = goal.progress.into_iter().chain((!goal.term.is_empty()).then_some(goal.term)).collect();
        indented(TipRow::new(goal.name, TipValue::Text(said.join(" \u{b7} "))).art(goal.art))
    }));

    match &pools {
        Ok(state) => {
            let table = &state.table;
            let status = table.position(&RowKey::new(format!("pool/{RESOURCE_POOL}")));
            let held: Vec<usize> = (0..table.len()).filter(|&row| text_at(table, row, OF_FACTION.key).as_deref() == Some(subject) && text_at(table, row, POOL.key).as_deref() == Some(RESOURCE_POOL)).collect();
            let amount_format = table.column(AMOUNT.key).map_or(Format::Integer, |at| table.columns()[at].format.clone());
            if let Some(why) = status.and_then(|row| cell_of(table, row, AMOUNT.key)).and_then(Cell::value).and_then(Value::reason) {
                skip(RESOURCES, why.as_str());
            } else if !held.is_empty() {
                rows.push(heading(RESOURCES));
                for row in held {
                    let name = cell_of(table, row, dataset::NAME.key).map_or_else(|| BLANK_VALUE.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)));
                    let value = cell_of(table, row, AMOUNT.key).map_or_else(|| TipValue::NotRecorded, |cell| shown(cell, &amount_format, None));
                    rows.push(indented(TipRow::new(name, value).art(cell_of(table, row, dataset::ART.key).and_then(Cell::art).cloned())));
                }
            }
        }
        Err(why_not) => skip(RESOURCES, why_not),
    }
    Ok(Tooltip::new(title, Some(hour), rows, NOWHERE).art(art))
}
