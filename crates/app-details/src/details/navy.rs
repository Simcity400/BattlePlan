use native_naval::detail::management::{self as m, NAVAL_MANAGEMENT};
use widget_data::format::format_value;
use widget_data::model::Table;
use widget_data::tooltip::{TipRow, TipValue, Tooltip};
use widget_data::{Format, NumberFormat, TextValue, Value};

use super::drill::{SHOWN, country_name, int_at, label_text, labels_of, slot_of, text_at, value_at};
use super::reader::Source;

pub const TITLE: &str = "Navy";
pub const REPAIR_RATE: &str = "navy: the exact naval repair rate is not recorded";
pub const NO_ROW: &str = "the country holds no fleet, task force, repair port or repair budget at this hour";

pub const ALLOCATION: &str = "Repair Allocation";
pub const USED_LABEL: &str = "Repair Dockyards Used";
pub const LIMIT_LABEL: &str = "Repair Dockyard Limit";
pub const FACTORIES_LABEL: &str = "Building Repair Factory Limit";
pub const FLEETS_LABEL: &str = "Fleets";
pub const TASK_FORCES_LABEL: &str = "Task Forces";
pub const PORTS_LABEL: &str = "Repair Ports";
pub const HOME_LABEL: &str = "Home Base";
pub const AUTOMATIC_LABEL: &str = "Automatic Home Base";
pub const SHIPS_LABEL: &str = "Current Strength";
pub const PRIORITY_LABEL: &str = "Repair Priority";
pub const SPLIT_LABEL: &str = "Split For Repair";
pub const REINFORCE_LABEL: &str = "Automatic Reinforcement";
pub const REFIT_LABEL: &str = "Refit Design";
pub const AFTER_LABEL: &str = "Refit Design After Repair";
pub const TEMPLATE_LABEL: &str = "AI Composition";
pub const TARGET_LABEL: &str = "Repair Target";
pub const REJOIN_LABEL: &str = "Rejoin After Repair";
pub const DETACHMENT_LABEL: &str = "Repair Detachment";
pub const INTENDED_LABEL: &str = "Intended";
pub const COUNTED_LABEL: &str = "Composition Count";
pub const PROGRESS_LABEL: &str = "refit progress";
pub const LINE_TARGET_LABEL: &str = "Last Recorded Target";
pub const COST_LABEL: &str = "Refit Cost";
pub const COST_READ_LABEL: &str = "Cost Read";
pub const DOCKYARDS_LABEL: &str = "Dockyard Allocation";
pub const PORT_PREFIX: &str = "Repair Port";
pub const ASSIGNED_LABEL: &str = "Assigned Dockyards";
pub const ETA_LABEL: &str = "Repair ETA";
pub const ON: &str = "On";
pub const OFF: &str = "Off";

fn heading(label: impl Into<String>) -> TipRow {
    TipRow::new(label, TipValue::Text(String::new())).strong()
}

fn indented(label: impl Into<String>, value: TipValue) -> TipRow {
    TipRow { indent: true, ..TipRow::new(label, value) }
}

fn read_hour(value: &Value) -> TipValue {
    match value.measured().and_then(|hour| i32::try_from(hour.trunc()).ok()) {
        Some(hour) => TipValue::Text(widget_data::date::format_date_time(hour)),
        None => shown(value, Format::Date, None),
    }
}

fn shown(value: &Value, format: Format, unit: Option<&str>) -> TipValue {
    format_value(value, &format, &SHOWN).map_or_else(|_| TipValue::NotRecorded, |formatted| TipValue::of(&formatted).unit(unit))
}

pub fn count(value: &Value) -> TipValue {
    shown(value, Format::Integer, None)
}

pub fn fixed(value: &Value, unit: &str) -> TipValue {
    shown(value, Format::Number(NumberFormat::new(2)), Some(unit))
}

pub fn switch(value: &Value) -> TipValue {
    match value {
        Value::Zero => TipValue::Text(OFF.to_owned()),
        Value::Known(known) if known.get().is_zero() => TipValue::Text(OFF.to_owned()),
        Value::Known(_) => TipValue::Text(ON.to_owned()),
        other => unread(other.reason()),
    }
}

pub fn text(value: Option<&TextValue>) -> TipValue {
    match value {
        Some(TextValue::Known(text) | TextValue::Partial { text, .. }) => TipValue::Text(text.as_str().to_owned()),
        Some(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why)) => unread(Some(why)),
        None => TipValue::NotRecorded,
    }
}

fn unread(why: Option<&widget_data::Reason>) -> TipValue {
    if let Some(why) = why {
        widget_data::missing::met_reason(why, None);
    }
    TipValue::NotRecorded
}

fn written(value: Option<&TextValue>) -> bool {
    value.is_some_and(|value| !matches!(value, TextValue::NotApplicable(_)))
}

fn hull(table: &Table, row: usize) -> TipValue {
    let figure = |key: &str| match shown(&value_at(table, row, key), Format::Number(NumberFormat::new(2)), None) {
        TipValue::Figure(figure) => Some(figure),
        _ => None,
    };
    match (figure(m::HULL), figure(m::MAXIMUM)) {
        (Some(hull), Some(maximum)) => TipValue::Figure(format!("{hull} / {maximum} HP")),
        (Some(hull), None) => TipValue::Figure(format!("{hull} HP")),
        (None, _) => TipValue::NotRecorded,
    }
}

fn collection(table: &Table, country: usize, key: &str, label: &str, rows: &mut Vec<TipRow>) -> bool {
    match value_at(table, country, key) {
        Value::Known(_) | Value::Zero => true,
        other => {
            if let Some(why) = other.reason() {
                crate::missing::met(label, why.as_str(), None);
            }
            rows.push(TipRow::new(label, TipValue::NotRecorded));
            false
        }
    }
}

fn name(table: &Table, row: usize) -> String {
    label_text(text_at(table, row, dataset::NAME.key).as_ref(), crate::missing::BLANK_VALUE)
}

pub fn read(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let ask: [&dataset::Descriptor; 2] = [&NAVAL_MANAGEMENT, &dataset::countries::COUNTRIES];
    let mut read = source.tables(&ask, hour).into_iter();
    let state = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()))?;
    if let Some(why_not) = &state.missing {
        return Err(why_not.to_string());
    }
    let countries = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()));
    let slot = slot_of(subject, countries.as_deref().ok()).ok_or_else(|| super::drill::BAD_SUBJECT.to_owned())?;
    let labels = labels_of(countries);
    let table = &state.table;
    let country = table.position(&m::country_key(slot)).ok_or_else(|| NO_ROW.to_owned())?;
    let mut rows = vec![
        heading(ALLOCATION),
        indented(USED_LABEL, count(&value_at(table, country, m::USED))),
        indented(LIMIT_LABEL, count(&value_at(table, country, m::LIMIT))),
        indented(FACTORIES_LABEL, count(&value_at(table, country, m::FACTORIES))),
    ];
    let prefix = m::prefix(slot);
    let owned: Vec<usize> = table.rows().iter().enumerate().filter(|(_, row)| row.key.as_str().starts_with(&prefix)).map(|(at, _)| at).collect();
    let of = |kind: i64| owned.iter().copied().filter(move |&at| int_at(table, at, m::KIND) == Some(kind));
    let under = |parent: usize, kind: i64| {
        let parent_key = format!("{}/", table.rows()[parent].key.as_str());
        of(kind).filter(move |&at| table.rows()[at].key.as_str().starts_with(&parent_key))
    };
    if collection(table, country, m::FLEETS, FLEETS_LABEL, &mut rows) {
        for fleet in of(m::FLEET) {
            rows.push(heading(name(table, fleet)));
            rows.push(indented(HOME_LABEL, text(text_at(table, fleet, m::PLACE).as_ref())));
            rows.push(indented(AUTOMATIC_LABEL, switch(&value_at(table, fleet, m::AUTOMATIC))));
        }
    }
    if collection(table, country, m::TASK_FORCES, TASK_FORCES_LABEL, &mut rows) {
        for task in of(m::TASK_FORCE) {
            rows.push(heading(name(table, task)));
            rows.push(indented(SHIPS_LABEL, shown(&value_at(table, task, m::SHIPS), Format::Integer, Some("ships"))));
            rows.push(indented(PRIORITY_LABEL, text(text_at(table, task, m::POLICY).as_ref())));
            rows.push(indented(SPLIT_LABEL, switch(&value_at(table, task, m::SPLIT))));
            rows.push(indented(REINFORCE_LABEL, switch(&value_at(table, task, m::REINFORCE))));
            rows.push(indented(REFIT_LABEL, text(text_at(table, task, m::DESIGN).as_ref())));
            rows.push(indented(AFTER_LABEL, text(text_at(table, task, m::AFTER).as_ref())));
            for (key, label) in [(m::TEMPLATE, TEMPLATE_LABEL), (m::PLACE, TARGET_LABEL), (m::REJOIN, REJOIN_LABEL)] {
                let held = text_at(table, task, key);
                if written(held.as_ref()) {
                    rows.push(indented(label, text(held.as_ref())));
                }
            }
            for detachment in under(task, m::DETACHMENT) {
                let position = int_at(table, detachment, m::POSITION).map_or_else(|| crate::missing::BLANK_VALUE.to_owned(), |n| n.to_string());
                rows.push(indented(format!("{DETACHMENT_LABEL} {position}"), TipValue::Text(name(table, detachment))));
            }
            for (kind, label) in [(m::INTENDED, INTENDED_LABEL), (m::COUNTED, COUNTED_LABEL)] {
                for entry in under(task, kind) {
                    let figure = |key: &str| match count(&value_at(table, entry, key)) {
                        TipValue::Figure(figure) => figure,
                        _ => crate::missing::BLANK_VALUE.to_owned(),
                    };
                    let value = format!("{} (role preference {}; design preference {})", figure(m::SHIPS), figure(m::ROLE), figure(m::PREFERENCE));
                    rows.push(indented(format!("{label}: {}", name(table, entry)), TipValue::Figure(value)));
                }
            }
            for ship in under(task, m::REFIT) {
                rows.push(indented(format!("{} {PROGRESS_LABEL}", name(table, ship)), fixed(&value_at(table, ship, m::PROGRESS), "IC")));
                rows.push(indented(LINE_TARGET_LABEL, text(text_at(table, ship, m::DESIGN).as_ref())));
                rows.push(indented(COST_LABEL, fixed(&value_at(table, ship, m::COST), "IC")));
                rows.push(indented(COST_READ_LABEL, read_hour(&value_at(table, ship, m::COST_READ))));
                rows.push(indented(DOCKYARDS_LABEL, shown(&value_at(table, ship, m::USED), Format::Integer, Some("dockyards"))));
            }
        }
    }
    if collection(table, country, m::PORTS, PORTS_LABEL, &mut rows) {
        for port in of(m::PORT) {
            rows.push(heading(format!("{PORT_PREFIX}: {}", name(table, port))));
            rows.push(indented(PRIORITY_LABEL, text(text_at(table, port, m::POLICY).as_ref())));
            rows.push(indented(ASSIGNED_LABEL, count(&value_at(table, port, m::USED))));
            let queued: Vec<usize> = under(port, m::QUEUED).collect();
            for &ship in &queued {
                let position = int_at(table, ship, m::POSITION).map_or_else(|| crate::missing::BLANK_VALUE.to_owned(), |n| n.to_string());
                rows.push(indented(format!("{position}. {}", name(table, ship)), hull(table, ship)));
            }
            if !queued.is_empty() {
                crate::missing::met(ETA_LABEL, REPAIR_RATE, Some(hour));
                rows.push(indented(ETA_LABEL, TipValue::NotRecorded));
            }
        }
    }
    Ok(Tooltip::new(format!("{} navy", country_name(&labels, slot)), Some(hour), rows, scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::details::drill::{NAVY, SPEC};
    use crate::details::layout::value_text;
    use crate::details::reader::{Readers, run};
    use crate::details::reading::Handle;
    use app_state::Machine;
    use app_state::details::{Area, Details, DetailsEvent, Fit, Opening, Origin, Shown};
    use dashboard_base::test_fixtures::{NAVY_HOURS, NAVY_SHIPS, NAVY_TASK_FORCES, fixture_navy_recording, navy_inputs, navy_read_at};
    use replay_data::rows::TableId;
    use std::sync::Arc;
    use widget_data::Fixed;

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn opened(name: &str) -> (Folder, crate::native::Opened) {
        let folder = Folder(std::env::temp_dir().join(format!("bp-navy-window-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder.0);
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("native.battleplan");
        fixture_navy_recording(&path, dashboard_core::test_fixtures::CAMPAIGN);
        let opened = crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
        (folder, opened)
    }

    fn values(facts: &Tooltip) -> Vec<(String, String)> {
        facts.rows.iter().map(|row| (row.label.clone(), value_text(&row.value).0)).collect()
    }

    fn whole(n: i64) -> String {
        value_text(&count(&Value::known(Fixed::integer(i128::from(n))))).0
    }

    fn exact(raw: i64) -> String {
        value_text(&fixed(&Value::known(Fixed::from_ratio(i128::from(raw), m::SCALE).unwrap()), "IC")).0.trim_end_matches(" IC").to_owned()
    }

    fn on(flag: bool) -> String {
        if flag { ON } else { OFF }.to_owned()
    }

    fn row(label: &str, value: impl Into<String>) -> (String, String) {
        (label.to_owned(), value.into())
    }

    fn expected(slot: u32, hour: i32) -> Vec<(String, String)> {
        let read = navy_inputs(hour);
        let dash = crate::missing::BLANK_VALUE;
        let unread = crate::missing::BLANK_VALUE;
        let [t1, t2, t3] = NAVY_TASK_FORCES;
        let ships = |task: u64| read.ships.iter().filter(|ship| ship.task_force == task).count() as i64;
        if slot == 8 {
            return vec![
                row(ALLOCATION, ""),
                row(USED_LABEL, unread),
                row(LIMIT_LABEL, unread),
                row(FACTORIES_LABEL, unread),
                row("zz_fleet_raw", ""),
                row(HOME_LABEL, "Bex Harbour"),
                row(AUTOMATIC_LABEL, unread),
                row(dash, ""),
                row(SHIPS_LABEL, format!("{} ships", whole(ships(t3)))),
                row(PRIORITY_LABEL, unread),
                row(SPLIT_LABEL, unread),
                row(REINFORCE_LABEL, unread),
                row(REFIT_LABEL, unread),
                row(AFTER_LABEL, unread),
            ];
        }
        let budget = &read.budgets[0];
        let first = &read.settings[0];
        let line = &navy_inputs(navy_read_at(TableId::ProductionLines, hour)).lines[0];
        let mender = read.ships.iter().find(|ship| ship.id == NAVY_SHIPS[2]).unwrap();
        let maximum = game_model::naval_yards::ship_maximum(read.models[2].counter.as_ref().unwrap().maximum_strength);
        let any = &read.composition[1];
        let mut out = vec![
            row(ALLOCATION, ""),
            row(USED_LABEL, whole(i64::from(budget.num_used_dockyards))),
            row(LIMIT_LABEL, whole(i64::from(budget.max_allowed_dockyards_to_repair))),
            row(FACTORIES_LABEL, whole(i64::from(budget.max_factories_for_repair))),
            row("Home Fleet", ""),
            row(HOME_LABEL, "Port Zed"),
            row(AUTOMATIC_LABEL, on(read.fleet_settings[0].automated_homebase != 0)),
            row("First Squadron", ""),
            row(SHIPS_LABEL, format!("{} ships", whole(ships(t1)))),
            row(PRIORITY_LABEL, "Repair at threshold"),
            row(SPLIT_LABEL, on(first.repair_split != 0)),
            row(REINFORCE_LABEL, on(first.auto_reinforcement != 0)),
            row(REFIT_LABEL, "Zed Class"),
            row(AFTER_LABEL, m::NONE),
        ];
        if game_model::naval_management::composition_chosen(first.composition_token, engine_executable::fixed_tokens::FixedToken::Unselected.id()) {
            out.push(row(TEMPLATE_LABEL, "Screening Line"));
        }
        out.extend([
            row(TARGET_LABEL, "Port Zed"),
            row(&format!("{DETACHMENT_LABEL} 1"), "Detached Group"),
            row(&format!("{INTENDED_LABEL}: Destroyer Line"), "4 (role preference 1; design preference 0)"),
            row(&format!("{COUNTED_LABEL}: {}", m::ANY_CLASS), format!("{} (role preference 0; design preference 2)", any.amount)),
            row(&format!("Zed Dauntless {PROGRESS_LABEL}"), format!("{} IC", exact(read.refit_progress[0].progress_raw))),
            row(LINE_TARGET_LABEL, "Zed Refit"),
            row(COST_LABEL, format!("{} IC", exact(line.cost_raw))),
            row(COST_READ_LABEL, widget_data::date::format_date_time(navy_read_at(TableId::ProductionLines, hour))),
            row(DOCKYARDS_LABEL, format!("{} dockyards", whole(i64::from(line.active_factories)))),
            row("Detached Group", ""),
            row(SHIPS_LABEL, format!("{} ships", whole(ships(t2)))),
            row(PRIORITY_LABEL, "NAVY_REPAIR_POLICY_2"),
            row(SPLIT_LABEL, OFF),
            row(REINFORCE_LABEL, OFF),
            row(REFIT_LABEL, m::NONE),
            row(AFTER_LABEL, "Zed Refit"),
            row(REJOIN_LABEL, "First Squadron"),
            row(&format!("{PORT_PREFIX}: Port Zed"), ""),
            row(PRIORITY_LABEL, "Normal priority"),
            row(ASSIGNED_LABEL, whole(i64::from(read.repairs[0].allocated_dockyards))),
            row("1. Zed Mender", format!("{} / {} HP", exact(mender.strength), exact(maximum))),
            row(ETA_LABEL, crate::missing::BLANK_VALUE),
        ]);
        out
    }

    #[test]
    fn the_navy_window_shows_each_standing_order_from_the_recording_at_every_hour() {
        let (_folder, opened) = opened("figures");
        let window = Handle::over(&opened.native.live(opened.recording.branches[0].id).unwrap());
        let mut changes = 0;
        let mut last = Vec::new();
        for hour in 0..NAVY_HOURS {
            let zed = read(&window, "ZZA#7", hour).unwrap();
            assert_eq!(zed.title, "Zedland navy");
            assert_eq!(values(&zed), expected(7, hour), "Zedland at hour {hour}");
            assert!(matches!(&zed.rows.last().unwrap().value, TipValue::NotRecorded), "the repair estimate needs the repair rate, which is not recorded");
            let bex = read(&window, "ZZB", hour).unwrap();
            assert_eq!(bex.title, "Bexmark navy");
            assert_eq!(values(&bex), expected(8, hour), "Bexmark at hour {hour}: no repair budget, fleet setting, task force name or repair settings recorded");
            changes += usize::from(!last.is_empty() && last != values(&zed));
            last = values(&zed);
        }
        assert!(changes > 0, "the standing orders change over the campaign");
        assert_eq!(read(&window, "ZZQ", 12).unwrap_err(), crate::details::drill::BAD_SUBJECT, "a country the recording does not hold opens nothing");
        println!("NAVY WINDOW: {NAVY_HOURS} hours, {changes} changes of Zedland's orders");
    }

    #[test]
    fn the_navy_window_asks_its_own_reader_once_and_leaves_no_interest_when_closed() {
        let (_folder, opened) = opened("asks");
        let (native, recording) = (&opened.native, &opened.recording);
        let branch = recording.branches[0].id;
        let dashboard = native.live(branch).unwrap();
        let reader = native.reader().clone();
        let before = reader.interest_held();
        let shown = Shown { recording: recording.id.clone(), revision: recording.revision.clone(), branch };
        let mut details = Details::default();
        let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
        let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
        let spec = &SPEC;
        for subject in ["ZZA#7", "ZZB#8"] {
            let opening = Opening { endpoint: NAVY.to_owned(), subject: subject.to_owned(), title: subject.to_owned(), from: Origin::Chrome, source: None, size: spec.size, fit: Fit::Anchored, shown: shown.clone(), hour: 12, stamp: 0, parent: None, pauses: false, playing: false, clock: Default::default() };
            let _ = details.step(DetailsEvent::Open(opening));
        }
        let mut readers = Readers::default();
        let jobs = readers.follow(&details);
        assert_eq!(jobs.len(), 2, "each window asks for its first picture");
        let mut kept = Vec::new();
        for job in &jobs {
            let (handle, facts, links) = run(job, || Ok(Arc::clone(&dashboard)));
            let handle = handle.expect("the window holds a handle on the reader");
            assert!(!std::ptr::eq(handle.live(), Arc::as_ptr(&dashboard)), "{}: the window's handle is its own", job.subject);
            assert_eq!(handle.counts().batches, 1, "{}: one batch at the hour for the first picture: a stateless chain form needs no hour before", job.subject);
            assert_ne!(facts.rows[0].label, crate::missing::BLANK_VALUE, "{}: the window reads its country: {:?}", job.subject, values(&facts));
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
        assert!(spec.endpoint == NAVY && crate::details::withheld_from_rows(false).contains(&NAVY) && !crate::details::withheld_from_rows(true).contains(&NAVY), "an older-format recording offers no link to the navy window");
    }
}
