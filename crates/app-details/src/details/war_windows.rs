use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::State;
use dataset::stream_replay::Run;
use views::series::Labels;
use views::{Beside, OptionValue, Side};
use widget_data::date::{format_date_time, month_name};
use widget_data::model::{Cell, RowKey, Table};
use widget_data::tooltip::{TipRow, TipValue, Tooltip};
use widget_data::{Format, Value};

use super::reader::{BAD_SUBJECT, NO_ROW, NOWHERE, Source, heading, indented, labels_of, refused, shown, text_of, text_of_tip, why};
use crate::missing::DASH;

pub const FACTION: &str = native_wars::faction_timeline::DETAIL;
pub const CONTRIBUTOR: &str = native_wars::contribution_measure::DETAIL;
pub const LOSSES: &str = native_land::losses_months_view::DETAIL;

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
pub const NO_MANIFEST: &str = "None";
pub const LOGO_LABEL: &str = "Logo";
pub const WAR: &str = "War";
pub const SIDE: &str = "Side";
pub const ONGOING: &str = "Ongoing";
pub const ENDED: &str = "Ended";
pub const AS_OF: &str = "As of";
pub const JOINED: &str = "Joined";
pub const LEFT: &str = "Left";
pub const CAPITULATED: &str = "Capitulated";
pub const BY_HOUR_LABEL: &str = "Contribution by Hour";
pub const MONTH: &str = "Month";
pub const TOTAL: &str = "Total";
pub const ARMIES_LABEL: &str = "Each Army and Army Group";
pub const EQUIPMENT_LABEL: &str = "Equipment Lost";

const NO_RUNS: &str = "no membership of this faction is recorded up to this hour";
const NO_MANIFEST_ROW: &str = "no manifest of this faction is recorded at this hour";
const BEFORE: &str = "it began before the recorded hours";
const UNSEEN: &str = "it ended inside a recording gap";
const NO_MEMBER: &str = "the country is not on either side of this war at this hour";
const NO_COUNTRY: &str = "the country held no slot at this hour";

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
        None => TipValue::NotApplicable(why(ONGOING)),
    }
}

fn span_text(first: &Run, last: &Run) -> String {
    let from = text_of_tip(&begun(first));
    match last.end {
        None => format!("Since {from}"),
        Some(_) => format!("{from} – {}", text_of_tip(&ended(last))),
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
        Ok(state) => state.table.position(&RowKey::new(subject)).and_then(|row| cell_of(&state.table, row, dataset::NAME.key)).map_or_else(|| DASH.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None))),
        Err(_) => DASH.to_owned(),
    };
    let mut rows = Vec::new();
    match &runs {
        Err(why_not) => rows.push(TipRow::new(STATUS, TipValue::NotRecorded(why(why_not)))),
        Ok(runs) if runs.is_empty() => rows.push(TipRow::new(STATUS, TipValue::NotRecorded(why(NO_RUNS)))),
        Ok(runs) => {
            let active = runs.iter().any(|run| run.end.is_none());
            rows.push(TipRow::new(STATUS, TipValue::Text(if active { ACTIVE } else { DISSOLVED }.to_owned())));
            if let Some(first) = runs.iter().min_by_key(|run| (run.start, !run.held_before)) {
                rows.push(TipRow::new(FOUNDED, begun(first)));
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
                .map(|(at, _)| (whole(cell_of(&state.table, at, SINCE.key)).unwrap_or(i64::MIN), cell_of(&state.table, at, dataset::NAME.key).map_or_else(|| DASH.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)))))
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
                let name = cell_of(table, row, dataset::NAME.key).map_or_else(|| DASH.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)));
                let progress = cell_of(table, row, PROGRESS.key).filter(|cell| cell.value().and_then(Value::measured).is_some());
                let value = match progress {
                    Some(cell) => shown(cell, &table.columns()[table.column(PROGRESS.key).unwrap_or(0)].format, PROGRESS.unit),
                    None => cell_of(table, row, STATE.key).map_or_else(|| TipValue::NotRecorded(why(NO_ROW)), |cell| shown(cell, &Format::Integer, None)),
                };
                let art = cell_of(table, row, dataset::ART.key).and_then(Cell::art).cloned();
                let term = text_at(table, row, TERM.key).unwrap_or_else(|| DASH.to_owned());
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
            Some((_, Cell::Text(widget_data::TextValue::NotApplicable(_)))) => TipRow::new(MANIFEST_LABEL, TipValue::Text(NO_MANIFEST.to_owned())),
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
                        let name = cell_of(table, row, dataset::NAME.key).map_or_else(|| DASH.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)));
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

fn war_id(text: &str) -> Option<native_wars::war_view::WarId> {
    let (first_hour, number) = text.split_once('.')?;
    Some(native_wars::war_view::WarId { first_hour: first_hour.parse().ok()?, number: number.parse().ok()? })
}

pub fn contributor(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    use native_wars::contribution_measure::{MEASURE_INDEX, MEASURES, shares};
    use native_wars::contributions::{CONTRIBUTIONS, PARTICIPATION};
    use native_wars::war_choice::{partial_reason, reads, select_war, share_value, war_options};
    use native_wars::war_history::{CAPITULATION_ROW, HOUR, KIND, PARTICIPANTS, SLOT, WAR_LABELS, lane, run_slot};
    let war_text = subject.split_once(':').map(|(war, _)| war).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let ask: Vec<&dataset::Descriptor> = std::iter::once(&CONTRIBUTIONS).chain(std::iter::once(&WAR_LABELS)).collect();
    let mut read = source.tables(&ask, hour).into_iter();
    let contributions = usable(read.next().unwrap_or_else(|| Err(NO_ROW.to_owned())))?;
    let war_labels = usable(read.next().unwrap_or_else(|| Err(NO_ROW.to_owned())));
    let table = &contributions.table;
    let row = table.position(&RowKey::new(subject)).ok_or_else(|| NO_ROW.to_owned())?;
    let slot = whole(cell_of(table, row, native_wars::contributions::SLOT.key));
    let name = cell_of(table, row, dataset::NAME.key).map_or_else(|| DASH.to_owned(), |cell| text_of_tip(&shown(cell, &Format::Integer, None)));

    let side = match &war_labels {
        Ok(state) => Side::Read(Arc::clone(state)),
        Err(why_not) => Side::Without(Arc::from(why_not.as_str())),
    };
    let sides = [side];
    let beside = Beside::new(&reads()[1..], &sides);
    let war_opts = war_options();
    let options = views::Options::of(war_opts, [(war_opts[0].name.to_owned(), OptionValue::Row(Some(Arc::from(war_text))))]).map_err(|why_not| why_not.to_string())?;
    let war = match select_war(&options, &contributions, &beside, hour) {
        Ok(views::Followed::Row(war)) => Ok(war),
        Ok(views::Followed::Absent(why_not)) => Err(why_not),
        Err(why_not) => Err(why_not.to_string()),
    };

    let mut rows = Vec::new();
    match &war {
        Ok(war) => {
            rows.push(TipRow::new(WAR, war.label.as_ref().map_or_else(|| TipValue::NotRecorded(why(NO_ROW)), |label| shown(&Cell::Text(label.clone()), &Format::Integer, None))));
            let placed = war.sides.iter().enumerate().find_map(|(pos, side)| side.members.iter().position(|member| member.key.as_str() == subject).map(|idx| (pos, idx)));
            match placed {
                Some((pos, idx)) => {
                    rows.push(TipRow::new(SIDE, TipValue::Text(war.side_titles[pos].to_owned())));
                    rows.push(TipRow::new(STATUS, TipValue::Text(if war.active { ONGOING } else { ENDED }.to_owned())));
                    if !war.active {
                        rows.push(TipRow::new(AS_OF, date(war.as_of)));
                    }
                    for (&(_, label), &col) in MEASURES.iter().zip(&MEASURE_INDEX) {
                        let (computed, missing) = shares(war, col);
                        let value = match computed[pos].members.iter().find(|member| member.who == idx) {
                            Some(member) => {
                                let permyriad = if col == PARTICIPATION { member.share_of_side } else { member.share_of_war };
                                share_value(permyriad, member.value, partial_reason(war.partial_group.as_deref(), member.partial).as_deref(), &missing)
                            }
                            None => Value::NotRecorded(why(war.sides[pos].members[idx].values[col].as_ref().err().map_or(missing.as_str(), String::as_str))),
                        };
                        let recorded = native_wars::contributions::MEASURE_COLUMNS[col];
                        let exact = cell_of(table, row, recorded.key).map(|cell| text_of_tip(&shown(cell, &table.columns()[table.column(recorded.key).unwrap_or(0)].format, None)));
                        rows.push(TipRow { exact, ..TipRow::new(label, shown(&Cell::Value(value), &Format::Share, None)) });
                    }
                }
                None => rows.push(TipRow::new(SIDE, TipValue::NotRecorded(why(NO_MEMBER)))),
            }
        }
        Err(why_not) => rows.push(TipRow::new(WAR, TipValue::NotRecorded(why(why_not)))),
    }

    let spans = match (war_id(war_text), slot.and_then(|slot| u32::try_from(slot).ok())) {
        (Some(id), Some(slot)) => source.spans(&PARTICIPANTS, hour).map(|runs| runs.into_iter().filter(|run| run.lane == lane(id) && run_slot(run.key) == slot).collect::<Vec<Run>>()),
        _ => Err(BAD_SUBJECT.to_owned()),
    };
    match spans {
        Ok(spans) if !spans.is_empty() => {
            let first = spans.iter().min_by_key(|run| run.start).unwrap_or(&spans[0]);
            rows.push(TipRow::new(JOINED, begun(first)));
            if spans.iter().all(|run| run.end.is_some())
                && let Some(last) = spans.iter().max_by_key(|run| run.end)
            {
                rows.push(TipRow::new(LEFT, ended(last)));
            }
        }
        Ok(_) => rows.push(TipRow::new(JOINED, TipValue::NotRecorded(why(NO_MEMBER)))),
        Err(why_not) => rows.push(TipRow::new(JOINED, TipValue::NotRecorded(why(&why_not)))),
    }
    if let (Ok(state), Some(slot)) = (&war_labels, slot) {
        let labels = &state.table;
        let fell = (0..labels.len()).find(|&at| text_at(labels, at, KIND.key).as_deref() == Some(CAPITULATION_ROW) && text_at(labels, at, native_wars::contributions::WAR.key).as_deref() == Some(war_text) && whole(cell_of(labels, at, SLOT.key)) == Some(slot));
        if let Some(at) = fell {
            rows.push(TipRow::new(CAPITULATED, whole(cell_of(labels, at, HOUR.key)).and_then(|at| i32::try_from(at).ok()).map_or_else(|| TipValue::NotRecorded(why(NO_ROW)), date)));
        }
    }
    rows.push(refused(BY_HOUR_LABEL, BY_HOUR));
    Ok(Tooltip::new(name, Some(hour), rows, NOWHERE))
}

pub fn losses_month(source: &dyn Source, subject: &str, at: i32) -> Result<Tooltip, String> {
    use native_land::losses_months::{LOSSES_MONTHS, month_last_hour};
    use views::series::{KEY, split};
    let tag = subject.split('/').next().filter(|tag| !tag.is_empty()).ok_or_else(|| BAD_SUBJECT.to_owned())?;
    let last = month_last_hour(at);
    let read_at = source.through().map_or(last, |through| last.min(through)).max(at);
    let ask: [&dataset::Descriptor; 2] = [&LOSSES_MONTHS, &dataset::countries::COUNTRIES];
    let mut read = source.tables(&ask, read_at).into_iter();
    let losses = usable(read.next().unwrap_or_else(|| Err(NO_ROW.to_owned())))?;
    let countries = usable(read.next().unwrap_or_else(|| Err(NO_ROW.to_owned())))?;
    let prefix = format!("{tag}#");
    let slot: u64 = countries.table.rows().iter().find_map(|row| row.key.as_str().strip_prefix(&prefix)?.parse().ok()).ok_or_else(|| NO_COUNTRY.to_owned())?;
    let labels = labels_of(Ok(Arc::clone(&countries)));
    let country = text_of_tip(&shown(&Cell::Text(labels.who(slot).0), &Format::Integer, None));
    let table = &losses.table;
    let key = table.column(KEY).ok_or_else(|| NO_ROW.to_owned())?;
    let fallback = table.columns().iter().position(|column| ![dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, views::series::SLOT, views::series::PART, KEY].contains(&&*column.key));
    let mut parts: [Option<(Value, Format)>; 3] = [None, None, None];
    for row in table.rows() {
        let Some((owner, part)) = row.cells[key].int().map(|raw| split(raw.cast_unsigned())) else { continue };
        let Some(spec) = LOSSES_MONTHS.columns.get(part as usize) else { continue };
        if owner != slot {
            continue;
        }
        let Some(at) = table.column(spec.key).or(fallback) else { continue };
        parts[part as usize] = Some((row.cells[at].value().cloned().unwrap_or_else(|| Value::NotRecorded(why(NO_ROW))), table.columns()[at].format.clone()));
    }
    let date = widget_data::date::game_date(at);
    let month = date.map_or_else(|| DASH.to_owned(), |date| format!("{} {}", month_name(date.month), date.year));
    let mut rows = vec![TipRow::new(MONTH, TipValue::Text(month.clone()))];
    if read_at < last {
        rows.push(TipRow::new(AS_OF, TipValue::Text(format_date_time(read_at))));
    }
    let mut total = Some(widget_data::Fixed::ZERO);
    let mut total_why: Option<String> = None;
    for (spec, part) in LOSSES_MONTHS.columns.iter().zip(&parts) {
        let (value, format) = part.clone().unwrap_or_else(|| (Value::NotRecorded(why(NO_ROW)), Format::Integer));
        match &value {
            Value::Known(known) => total = total.and_then(|sum| sum.checked_add(known.get()).ok()),
            Value::Zero => {}
            Value::NotRecorded(reason) | Value::NotApplicable(reason) | Value::Pending(reason) => {
                total = None;
                total_why.get_or_insert_with(|| reason.as_str().to_owned());
            }
            Value::Partial { reason, .. } => {
                total = None;
                total_why.get_or_insert_with(|| reason.as_str().to_owned());
            }
        }
        rows.push(TipRow::new(spec.label, shown(&Cell::Value(value), &format, spec.unit)));
    }
    let total = total.map_or_else(|| Value::NotRecorded(why(total_why.as_deref().unwrap_or(NO_ROW))), Value::known);
    rows.push(TipRow::new(TOTAL, shown(&Cell::Value(total), &Format::Integer, LOSSES_MONTHS.columns[0].unit)).strong());
    rows.push(refused(ARMIES_LABEL, ARMIES));
    rows.push(refused(EQUIPMENT_LABEL, EQUIPMENT));
    Ok(Tooltip::new(format!("{country}: army losses, {month}"), Some(read_at), rows, NOWHERE))
}
