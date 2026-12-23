use std::cmp::Reverse;

use dataset::State;
use dataset::catalogue::PART;
use native_naval::detail::management::{self as m, NAVAL_MANAGEMENT};
use native_world::navy_classes::NAVY_CLASSES;
use widget_data::format::{format_value, grouped, plural};
use widget_data::model::{Paint, Table};
use widget_data::tooltip::{Of, Share, TipRow, TipValue, Tooltip};
use widget_data::{Format, NumberFormat, TextValue, Value};

use super::drill::{SHOWN, country_name, int_at, label_text, slot_of, text_at, value_at};
use super::reader::{NOWHERE, Source, heading, indented, labels_of};

pub const TITLE: &str = "Navy";
pub const NO_ROW: &str = "the country holds no fleet, task force, repair port or repair budget at this hour";

pub const TASK_FORCE: &str = "Task Force";
pub const MISSION: &str = "Mission";
pub const ENGAGEMENT: &str = "Engagement";
pub const PRIORITY: &str = "Repair Priority";
pub const SHIPS: &str = "Ships";
pub const UNASSIGNED: &str = "Unassigned";
pub const FLEETS: &str = "Fleets";
pub const TASK_FORCES: &str = "Task Forces";
pub const PORTS: &str = "Repair Ports";
pub const DOCKYARDS: &str = "Repair Dockyards";
pub const REPAIRS: &str = "Repairs";
pub const SPLITS: &str = "Splits For Repair";
pub const REINFORCES: &str = "Reinforces Automatically";
const CLASS: &str = "class:";

fn shown(value: &Value, format: Format, unit: Option<&str>) -> TipValue {
    format_value(value, &format, &SHOWN).map_or_else(|_| TipValue::NotRecorded, |formatted| TipValue::of(&formatted).unit(unit))
}

fn count(value: &Value) -> TipValue {
    shown(value, Format::Integer, None)
}

fn figure(table: &Table, row: usize, key: &str, format: Format) -> Option<String> {
    match shown(&value_at(table, row, key), format, None) {
        TipValue::Figure(figure) => Some(figure),
        _ => None,
    }
}

fn of_two(table: &Table, row: usize, (done, all): (&str, &str), format: &Format, unit: &str) -> TipValue {
    match (figure(table, row, done, format.clone()), figure(table, row, all, format.clone())) {
        (Some(done), Some(all)) => TipValue::Figure(format!("{done} / {all} {unit}")),
        (Some(done), None) => TipValue::Figure(format!("{done} {unit}")),
        (None, _) => TipValue::NotRecorded,
    }
}

fn words(table: &Table, row: usize, key: &str) -> String {
    match text_at(table, row, key) {
        Some(TextValue::Known(text) | TextValue::Partial { text, .. }) => text.as_str().to_owned(),
        Some(TextValue::NotRecorded(why) | TextValue::Pending(why)) => {
            widget_data::missing::met_reason(&why, None);
            String::new()
        }
        Some(TextValue::NotApplicable(_)) | None => String::new(),
    }
}

fn set(table: &Table, row: usize, key: &str) -> bool {
    int_at(table, row, key).is_some_and(|on| on != 0)
}

fn name(table: &Table, row: usize) -> String {
    label_text(text_at(table, row, dataset::NAME.key).as_ref(), crate::missing::BLANK_VALUE)
}

fn amount(table: &Table, row: usize, key: &str) -> u64 {
    int_at(table, row, key).and_then(|ships| u64::try_from(ships).ok()).unwrap_or(0)
}

struct Class {
    key: String,
    name: String,
    paint: Paint,
}

struct Classes(Vec<Class>);

impl Classes {
    fn of(state: Option<&State>) -> Self {
        let columns = state.into_iter().flat_map(|state| state.table.columns()).filter_map(|column| Some((column.key.strip_prefix(PART)?, column))).filter(|(key, _)| !key.is_empty());
        Self(columns.zip(0..).map(|((key, column), slot)| Class { key: key.to_owned(), name: column.label.to_string(), paint: column.paint.unwrap_or(Paint::Series(slot)) }).collect())
    }

    fn at(&mut self, token: &str, name: &str) -> usize {
        let key = format!("{CLASS}{token}");
        self.0.iter().position(|class| class.key == key).unwrap_or_else(|| {
            let slot = u8::try_from(self.0.len()).unwrap_or(u8::MAX);
            self.0.push(Class { key, name: name.to_owned(), paint: Paint::Series(slot) });
            self.0.len() - 1
        })
    }

    fn mix(&self, ships: &[u64]) -> Vec<Share> {
        self.0.iter().zip(ships).filter(|(_, ships)| **ships > 0).map(|(class, &amount)| Share { name: class.name.clone(), figure: grouped(amount), paint: class.paint, amount }).collect()
    }
}

#[derive(Default)]
struct Force {
    ships: u64,
    classes: Vec<u64>,
    rows: Vec<TipRow>,
}

impl Force {
    fn add(&mut self, class: usize, ships: u64) {
        if self.classes.len() <= class {
            self.classes.resize(class + 1, 0);
        }
        self.classes[class] += ships;
    }
}

fn in_table(row: TipRow, cells: [String; 3]) -> TipRow {
    TipRow { cells: cells.into(), ..row }
}

fn orders(table: &Table, task: usize) -> Vec<String> {
    let named = |key: &str, says: &dyn Fn(&str) -> String| Some(words(table, task, key)).filter(|name| !name.is_empty()).map(|name| says(&name));
    let chosen = |key: &str, says: &dyn Fn(&str) -> String| named(key, says).filter(|_| words(table, task, key) != m::NONE);
    [
        named(m::PLACE, &|port| format!("Repairing At {port}")),
        named(m::REJOIN, &|task_force| format!("Then Rejoins {task_force}")),
        chosen(m::DESIGN, &|design| format!("Refits To {design}")),
        chosen(m::AFTER, &|design| format!("Refits To {design} After Repair")),
        set(table, task, m::SPLIT).then(|| SPLITS.to_owned()),
        set(table, task, m::REINFORCE).then(|| REINFORCES.to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn read(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let ask: [&dataset::Descriptor; 3] = [&NAVAL_MANAGEMENT, &dataset::countries::COUNTRIES, &NAVY_CLASSES];
    let mut read = source.tables(&ask, hour).into_iter();
    let state = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()))?;
    if let Some(why_not) = &state.missing {
        return Err(why_not.to_string());
    }
    let countries = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()));
    let counted = read.next().and_then(Result::ok).filter(|state| state.missing.is_none());
    let slot = slot_of(subject, countries.as_deref().ok()).ok_or_else(|| super::drill::BAD_SUBJECT.to_owned())?;
    let labels = labels_of(countries);
    let table = &state.table;
    let country = table.position(&m::country_key(slot)).ok_or_else(|| NO_ROW.to_owned())?;
    let prefix = m::prefix(slot);
    let owned: Vec<usize> = table.rows().iter().enumerate().filter(|(_, row)| row.key.as_str().starts_with(&prefix)).map(|(at, _)| at).collect();
    let of = |kind: i64| owned.iter().copied().filter(move |&at| int_at(table, at, m::KIND) == Some(kind));
    let under = |parent: usize, kind: i64| {
        let parent_key = format!("{}/", table.rows()[parent].key.as_str());
        of(kind).filter(move |&at| table.rows()[at].key.as_str().starts_with(&parent_key))
    };
    for (key, label) in [(m::FLEETS, FLEETS), (m::TASK_FORCES, TASK_FORCES), (m::PORTS, PORTS)] {
        if let Some(why) = value_at(table, country, key).reason() {
            crate::missing::met(label, why.as_str(), Some(hour));
        }
    }

    let mut classes = Classes::of(counted.as_deref());
    let mut total = Force::default();
    let mut fleets: Vec<(Option<usize>, Force)> = of(m::FLEET).map(|fleet| (Some(fleet), Force::default())).collect();
    let mut tasks: Vec<usize> = of(m::TASK_FORCE).collect();
    tasks.sort_by_key(|&task| Reverse(amount(table, task, m::SHIPS)));
    for task in tasks {
        let key = int_at(table, task, m::FLEET_OF).map(|fleet| m::fleet_key(slot, fleet as u64));
        let at = fleets.iter().position(|(fleet, _)| fleet.map(|fleet| &table.rows()[fleet].key) == key.as_ref()).unwrap_or_else(|| {
            fleets.push((None, Force::default()));
            fleets.len() - 1
        });
        let mut force = Force { ships: amount(table, task, m::SHIPS), ..Force::default() };
        for entry in under(task, m::COUNTED) {
            let class = classes.at(&words(table, entry, m::CLASS), &name(table, entry));
            let ships = amount(table, entry, m::SHIPS);
            for held in [&mut force, &mut fleets[at].1, &mut total] {
                held.add(class, ships);
            }
        }
        fleets[at].1.ships += force.ships;
        total.ships += force.ships;
        let cells = [m::MISSION, m::ENGAGEMENT, m::POLICY].map(|key| words(table, task, key));
        let mix = classes.mix(&force.classes);
        let rows = &mut fleets[at].1.rows;
        rows.push(TipRow { mix, ..in_table(indented(TipRow::new(name(table, task), count(&value_at(table, task, m::SHIPS)))), cells) });
        let said = orders(table, task);
        if !said.is_empty() {
            rows.push(indented(TipRow::new(said.join(" \u{b7} "), TipValue::Text(String::new()))));
        }
        for ship in under(task, m::REFIT) {
            rows.push(indented(TipRow::new(format!("{} \u{2192} {}", name(table, ship), words(table, ship, m::DESIGN)), of_two(table, ship, (m::PROGRESS, m::COST), &Format::Number(NumberFormat::new(0)), "IC"))));
        }
    }

    let (used, limit) = (figure(table, country, m::USED, Format::Integer), figure(table, country, m::LIMIT, Format::Integer));
    let dockyards = used.zip(limit).map_or_else(String::new, |(used, limit)| format!("{used} / {limit} {DOCKYARDS}"));
    let mut rows = vec![TipRow { mix: classes.mix(&total.classes), ..TipRow::new(format!("{} {}", grouped(total.ships), plural(total.ships, "Ship", SHIPS)), TipValue::Text(dockyards)).strong() }];
    fleets.retain(|(_, force)| !force.rows.is_empty());
    fleets.sort_by_key(|(fleet, force)| (fleet.is_none(), Reverse(force.ships)));
    if !fleets.is_empty() {
        rows.push(TipRow { divider: true, ..in_table(TipRow::new(TASK_FORCE, TipValue::Text(SHIPS.to_owned())), [MISSION, ENGAGEMENT, PRIORITY].map(str::to_owned)) });
    }
    for (fleet, force) in fleets {
        let named = fleet.map_or_else(|| UNASSIGNED.to_owned(), |fleet| name(table, fleet));
        let several = force.rows.iter().filter(|row| !row.cells.is_empty()).count() > 1;
        let (mix, ships) = if several { (classes.mix(&force.classes), TipValue::Figure(grouped(force.ships))) } else { (Vec::new(), TipValue::Text(String::new())) };
        let mut row = TipRow { mix, ..in_table(TipRow::new(named, ships).strong(), Default::default()) };
        if let Some(home) = fleet.map(|fleet| words(table, fleet, m::PLACE)).filter(|home| !home.is_empty()) {
            row = row.aside(Of::sub(), home);
        }
        rows.push(row);
        rows.extend(force.rows);
    }

    let mut repairs = Vec::new();
    for port in of(m::PORT) {
        let queued: Vec<usize> = under(port, m::QUEUED).collect();
        let assigned = amount(table, port, m::USED);
        if queued.is_empty() && assigned == 0 {
            continue;
        }
        repairs.push(TipRow::new(name(table, port), count(&value_at(table, port, m::USED)).unit(Some(plural(assigned, "Dockyard", "Dockyards")))));
        repairs.extend(queued.into_iter().map(|ship| indented(TipRow::new(name(table, ship), of_two(table, ship, (m::HULL, m::MAXIMUM), &Format::Number(NumberFormat::new(0)), "HP")))));
    }
    if !repairs.is_empty() {
        rows.push(heading(REPAIRS));
        rows.extend(repairs);
    }
    Ok(Tooltip::new(format!("{} {TITLE}", country_name(&labels, slot)), Some(hour), rows, NOWHERE).art(labels.who(u64::from(slot)).2))
}
