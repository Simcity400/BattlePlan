use replay_data::cadence::{Cadence, STAGGER_PERIOD, cadence};
use replay_data::rows::facility_operand as kinds;
use replay_data::rows::{ProjectFacilityOperand, ProjectHistoryRow, ProjectProgramRow, Recorded, ScientistDailyRow, TableId};


pub(crate) const VISIBILITY_STATE: &str = "Scientist retained visibility-template state is unavailable";
pub(crate) const VISIBILITY_ORIGIN: &str = "Scientist visibility: nonempty retained role has no recorded authored origin";
pub(crate) const VISIBILITY_PATH: &str = "Where this scientist came from could not be read from the recording";
pub const VISIBILITY_ABSENT: &str = "Where this scientist came from is not in the recording's game content";
pub const VISIBILITY_MANY: &str = "Scientist visibility: retained role origin identifies multiple bodies";
pub(crate) const FACILITY_SCALAR: &str = "Facility speed lacks a required scalar";
pub(crate) const FACILITY_ASSIGNMENTS: &str = "Facility speed lacks its assignment occurrences";
pub(crate) const FACILITY_SKILL: &str = "Facility speed lacks an assigned scientist skill factor";
pub(crate) const FACILITY_STATE: &str = "Facility speed lacks a state modifier";
pub(crate) const UNREAD_AT_CHOICE: &str = "The project was not read at the choice hour, so its values then are not recorded";
pub(crate) const UNPROVEN_PROJECT: &str = "The project read at the choice hour is not proven to be this one";
pub(crate) const OTHER_OWNER: &str = "The project's owner is not this country at this iteration's hour";

pub fn is_completion(row: &ProjectHistoryRow, marker: u32) -> bool {
    row.prototype_reward_handle == marker && row.option_handle == marker
}

pub fn history_of(rows: &[ProjectHistoryRow], owner: u32, project: u32) -> Vec<&ProjectHistoryRow> {
    let mut mine: Vec<&ProjectHistoryRow> = rows.iter().filter(|row| row.owner == owner && row.project == project).collect();
    mine.sort_by_key(|row| row.ordinal);
    mine
}

pub fn attempts<'r>(history: &[&'r ProjectHistoryRow], marker: u32) -> Vec<(bool, &'r ProjectHistoryRow)> {
    let current = history.iter().rposition(|row| is_completion(row, marker)).map_or(0, |at| at + 1);
    history.iter().enumerate().filter(|(_, row)| !is_completion(row, marker)).map(|(at, row)| (at < current, *row)).collect()
}

pub struct ChoiceHour<'f> {
    pub definition: Option<u32>,
    pub projects_read: Option<i32>,
    pub history_read: Option<i32>,
    pub history: Vec<&'f ProjectHistoryRow>,
    pub owned: bool,
}

pub fn same_project(listing: &[&ProjectHistoryRow], chosen: &ProjectHistoryRow, definition: u32, then: &ChoiceHour<'_>, marker: u32) -> Result<(), &'static str> {
    if !then.owned {
        return Err(OTHER_OWNER);
    }
    if then.projects_read != Some(chosen.date) {
        return Err(UNREAD_AT_CHOICE);
    }
    if then.definition != Some(definition) || then.history_read != Some(chosen.date) {
        return Err(UNPROVEN_PROJECT);
    }
    let clicked = listing.iter().position(|row| row.ordinal == chosen.ordinal).ok_or(UNPROVEN_PROJECT)?;
    let count = then.history.len();
    let between = if clicked < count { clicked + 1..count } else { count..clicked };
    let restarted = listing.get(between).unwrap_or_default().iter().any(|row| is_completion(row, marker));
    if then.history.len() > listing.len() || then.history.iter().zip(listing).any(|(then, now)| then != now) || restarted {
        return Err(UNPROVEN_PROJECT);
    }
    Ok(())
}

pub fn daily_read(table: TableId, hour: i32) -> i32 {
    match cadence(table) {
        Cadence::Daily(slot) => hour - (hour - slot as i32).rem_euclid(STAGGER_PERIOD),
        _ => hour,
    }
}

pub fn visibility_without_world(row: &ScientistDailyRow) -> Result<Option<bool>, &'static str> {
    match row.template_visibility {
        Recorded::Value(Some(0 | 2)) => Ok(Some(true)),
        Recorded::Value(Some(1)) => Ok(None),
        _ => Err(VISIBILITY_STATE),
    }
}

pub fn visibility_origin(row: &ScientistDailyRow) -> Result<(&str, u32), &'static str> {
    let Recorded::Value(Some(origin)) = &row.template_origin else { return Err(VISIBILITY_ORIGIN) };
    let path = std::str::from_utf8(&origin.file).map_err(|_| VISIBILITY_PATH)?;
    Ok((path, origin.line))
}

fn multiply(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b) / 100_000
}

pub fn facility_speed(program: &ProjectProgramRow, sources: &[ProjectFacilityOperand]) -> Result<i64, &'static str> {
    let scalar = |kind| sources.iter().find(|source| source.kind == kind).map(|source| source.raw).ok_or(FACILITY_SCALAR);
    let skills = sources.iter().filter(|source| source.kind == kinds::SKILL).fold(100_000, |value, source| multiply(value, source.raw));
    let Recorded::Value(Some(assignments)) = &program.assignments else { return Err(FACILITY_ASSIGNMENTS) };
    if program.active_project.is_some() && sources.iter().filter(|source| source.kind == kinds::SKILL).count() != assignments.len() {
        return Err(FACILITY_SKILL);
    }
    let mut modifiers = 100_000;
    for country in sources.iter().filter(|source| source.kind == kinds::COUNTRY) {
        let state = sources.iter().find(|source| source.kind == kinds::STATE && source.ordinal == country.ordinal).ok_or(FACILITY_STATE)?;
        modifiers = multiply(state.raw, multiply(country.raw, modifiers));
        let mut scientists = 100_000;
        for ordinal in 0..assignments.len() {
            let mut scientist = sources
                .iter()
                .find(|source| source.kind == kinds::INJURY && source.ordinal == country.ordinal && source.assignment as usize == ordinal)
                .map_or(100_000, |source| source.raw);
            for source in sources.iter().filter(|source| source.kind == kinds::TRAIT && source.ordinal == country.ordinal && source.assignment as usize == ordinal) {
                scientist = multiply(scientist, source.raw);
            }
            scientists = multiply(scientists, scientist);
        }
        modifiers = multiply(scientists, modifiers);
    }
    Ok(multiply(multiply(multiply(multiply(scalar(kinds::SUPPLY)?, skills), modifiers.max(0)), scalar(kinds::RESOURCES)?), scalar(kinds::BUILDING)?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Factor,
    Progress,
    Bonus,
    Experience,
    Unknown,
}

pub fn facility_kind(kind: u32) -> (&'static str, Unit) {
    match kind {
        kinds::BUILDING => ("Building health", Unit::Factor),
        kinds::SUPPLY => ("Supply utilization", Unit::Factor),
        kinds::RESOURCES => ("Acquired resources", Unit::Factor),
        kinds::BASIC => ("Basic research speed", Unit::Factor),
        kinds::SKILL => ("Scientist skill", Unit::Factor),
        kinds::COUNTRY => ("Country modifier", Unit::Factor),
        kinds::STATE => ("State modifier", Unit::Factor),
        kinds::TRAIT => ("Scientist trait", Unit::Factor),
        kinds::INJURY => ("Scientist injury", Unit::Factor),
        kinds::BREAKTHROUGH => ("Daily breakthrough progress", Unit::Progress),
        kinds::TECHNOLOGY => ("Technology research bonus", Unit::Bonus),
        kinds::EXPERIENCE => ("Daily scientist experience", Unit::Experience),
        _ => ("Unknown facility operand", Unit::Unknown),
    }
}

pub fn facility_value(operand: &ProjectFacilityOperand) -> i64 {
    if operand.kind == kinds::BREAKTHROUGH { operand.raw.wrapping_mul(100_000) / 10_000_000 } else { operand.raw }
}
