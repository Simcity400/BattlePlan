use replay_data::cadence::{Cadence, STAGGER_PERIOD, cadence};
use replay_data::rows::facility_operand as kinds;
use replay_data::rows::{ProjectFacilityOperand, ProjectHistoryRow, ProjectProgramRow, Recorded, ScientistDailyRow, TableId};


pub const VISIBILITY_STATE: &str = "Scientist retained visibility-template state is unavailable";
pub const VISIBILITY_ORIGIN: &str = "Scientist visibility: nonempty retained role has no recorded authored origin";
pub const VISIBILITY_PATH: &str = "Where this scientist came from could not be read from the recording";
pub const VISIBILITY_ABSENT: &str = "Where this scientist came from is not in the recording's game content";
pub const VISIBILITY_MANY: &str = "Scientist visibility: retained role origin identifies multiple bodies";
pub const FACILITY_SCALAR: &str = "Facility speed lacks a required scalar";
pub const FACILITY_ASSIGNMENTS: &str = "Facility speed lacks its assignment occurrences";
pub const FACILITY_SKILL: &str = "Facility speed lacks an assigned scientist skill factor";
pub const FACILITY_STATE: &str = "Facility speed lacks a state modifier";
pub const UNREAD_AT_CHOICE: &str = "The project was not read at the choice hour, so its values then are not recorded";
pub const UNPROVEN_PROJECT: &str = "The project read at the choice hour is not proven to be this one";
pub const OTHER_OWNER: &str = "The project's owner is not this country at this iteration's hour";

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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::rows::{ProjectScientistAssignment, ScientistTemplateOrigin};

    const COMPLETION_MARKER: u32 = 99;

    fn choice(ordinal: u32, date: i32) -> ProjectHistoryRow {
        ProjectHistoryRow { owner: 9, project: 3, ordinal, prototype_reward_handle: 41, option_handle: 42, date, ..Default::default() }
    }

    fn completion(ordinal: u32, date: i32) -> ProjectHistoryRow {
        ProjectHistoryRow { owner: 9, project: 3, ordinal, prototype_reward_handle: COMPLETION_MARKER, option_handle: COMPLETION_MARKER, date, ..Default::default() }
    }

    #[test]
    fn a_projects_iterations_split_at_its_last_completion_and_a_choice_is_proven_only_by_its_own_hours_reads() {
        let rows = vec![choice(0, 2), completion(1, 3), choice(2, 5), ProjectHistoryRow { owner: 9, project: 4, ..choice(0, 1) }, choice(3, 6)];
        let listing = history_of(&rows, 9, 3);
        let split: Vec<(bool, u32)> = attempts(&listing, COMPLETION_MARKER).into_iter().map(|(earlier, row)| (earlier, row.ordinal)).collect();
        assert_eq!(split, [(true, 0), (false, 2), (false, 3)], "a choice before the last completion is an earlier attempt's; the completion itself is no iteration");
        let half = ProjectHistoryRow { option_handle: 42, ..completion(1, 3) };
        assert!(!is_completion(&half, COMPLETION_MARKER), "a completion names the marker as both reward and option");

        fn then(history: &[ProjectHistoryRow], read: (i32, i32), definition: u32, owned: bool) -> ChoiceHour<'_> {
            ChoiceHour { definition: Some(definition), projects_read: Some(read.0), history_read: Some(read.1), history: history.iter().collect(), owned }
        }
        let all = [choice(0, 2), completion(1, 3), choice(2, 5), choice(3, 6)];
        let listed: Vec<&ProjectHistoryRow> = all.iter().collect();
        assert_eq!(same_project(&listed, &all[2], 77, &then(&all[..3], (5, 5), 77, true), COMPLETION_MARKER), Ok(()));
        assert_eq!(same_project(&listed, &all[2], 77, &then(&all[..3], (4, 5), 77, true), COMPLETION_MARKER), Err(UNREAD_AT_CHOICE));
        assert_eq!(same_project(&listed, &all[2], 77, &then(&all[..3], (5, 4), 77, true), COMPLETION_MARKER), Err(UNPROVEN_PROJECT));
        assert_eq!(same_project(&listed, &all[2], 77, &then(&all[..3], (5, 5), 78, true), COMPLETION_MARKER), Err(UNPROVEN_PROJECT));
        assert_eq!(same_project(&listed, &all[2], 77, &then(&all[..3], (5, 5), 77, false), COMPLETION_MARKER), Err(OTHER_OWNER));
        assert_eq!(same_project(&listed, &all[0], 77, &then(&all[..2], (2, 2), 77, true), COMPLETION_MARKER), Err(UNPROVEN_PROJECT), "a completion after the choice within its own hour's history restarts the project");
        let rewritten = [ProjectHistoryRow { option_handle: 43, ..choice(0, 2) }];
        assert_eq!(same_project(&listed, &all[3], 77, &then(&rewritten, (6, 6), 77, true), COMPLETION_MARKER), Err(UNPROVEN_PROJECT), "a history the listing does not continue is another attempt's");
    }

    #[test]
    fn a_daily_read_is_the_last_refresh_of_its_slot_and_a_scientists_template_decides_visibility_or_names_its_origin() {
        assert_eq!(daily_read(TableId::ScientistDaily, 30), 28);
        assert_eq!(daily_read(TableId::ScientistDaily, 28), 28);
        assert_eq!(daily_read(TableId::ScientistDaily, 27), 4);
        assert_eq!(daily_read(TableId::ScientistDaily, 3), -20);
        assert_eq!(daily_read(TableId::Projects, 30), 30, "only a daily table waits for its slot");
        let mut scientist = ScientistDailyRow { template_visibility: Recorded::Value(Some(0)), ..Default::default() };
        assert_eq!(visibility_without_world(&scientist), Ok(Some(true)));
        scientist.template_visibility = Recorded::Value(Some(2));
        assert_eq!(visibility_without_world(&scientist), Ok(Some(true)));
        scientist.template_visibility = Recorded::Value(Some(1));
        assert_eq!(visibility_without_world(&scientist), Ok(None));
        assert_eq!(visibility_origin(&scientist), Err(VISIBILITY_ORIGIN));
        scientist.template_origin = Recorded::Value(Some(ScientistTemplateOrigin { file: b"common/characters/zz.txt".to_vec(), line: 4 }));
        assert_eq!(visibility_origin(&scientist), Ok(("common/characters/zz.txt", 4)));
        scientist.template_visibility = Recorded::NotRecorded;
        assert_eq!(visibility_without_world(&scientist), Err(VISIBILITY_STATE));
    }

    #[test]
    fn facility_speed_keeps_the_games_operand_order_scientist_grouping_and_repeated_occurrences() {
        let mut program = ProjectProgramRow { active_project: Some(7), assignments: Recorded::Value(Some(vec![ProjectScientistAssignment::default(); 2])), ..Default::default() };
        let operand = |kind, ordinal, assignment, raw| ProjectFacilityOperand { kind, ordinal, assignment, raw, ..Default::default() };
        let mut values = vec![
            operand(kinds::BUILDING, 0, 0, 75123),
            operand(kinds::SUPPLY, 0, 0, 87654),
            operand(kinds::RESOURCES, 0, 0, 65432),
            operand(kinds::SKILL, 0, 0, 112345),
            operand(kinds::SKILL, 0, 1, 103456),
        ];
        for ordinal in 0..2 {
            values.extend([
                operand(kinds::COUNTRY, ordinal, 0, 125678),
                operand(kinds::STATE, ordinal, 0, 92345),
                operand(kinds::INJURY, ordinal, 0, 50000),
                operand(kinds::TRAIT, ordinal, 0, 112345),
                operand(kinds::TRAIT, ordinal, 0, 110001),
                operand(kinds::INJURY, ordinal, 1, 100000),
                operand(kinds::TRAIT, ordinal, 1, 104321),
            ]);
        }
        let one_scientist = multiply(multiply(50000, 112345), 110001);
        let scientists = multiply(one_scientist, 104321);
        let modifier = |previous| multiply(scientists, multiply(92345, multiply(125678, previous)));
        let expected = multiply(multiply(multiply(multiply(87654, multiply(112345, 103456)), modifier(modifier(100000))), 65432), 75123);
        assert_eq!(facility_speed(&program, &values), Ok(expected));
        values.retain(|source| source.kind != kinds::SKILL || source.assignment == 0);
        assert_eq!(facility_speed(&program, &values), Err(FACILITY_SKILL));
        program.active_project = None;
        values.retain(|source| matches!(source.kind, kinds::BUILDING | kinds::SUPPLY | kinds::RESOURCES));
        assert_eq!(facility_speed(&program, &values), Ok(multiply(multiply(87654, 65432), 75123)));
        values.retain(|source| source.kind != kinds::BUILDING);
        assert_eq!(facility_speed(&program, &values), Err(FACILITY_SCALAR));
        program.assignments = Recorded::NotRecorded;
        assert_eq!(facility_speed(&program, &values), Err(FACILITY_ASSIGNMENTS));
        assert_eq!(facility_value(&operand(kinds::BREAKTHROUGH, 0, 0, 2_500_000)), 25_000, "breakthrough progress is recorded at a hundred times the factor scale");
        assert_eq!(facility_kind(kinds::TECHNOLOGY), ("Technology research bonus", Unit::Bonus));
    }
}
