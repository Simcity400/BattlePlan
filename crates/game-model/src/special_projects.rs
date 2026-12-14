use std::collections::HashSet;

pub const PHASE_COMPLETED: u32 = 0xe8;
pub const STAGGER_PERIOD: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HistoryEntry {
    pub ordinal: u32,
    pub reward: u32,
    pub option: u32,
    pub date: i32,
}

impl HistoryEntry {
    pub const fn is_completion(self, marker: u32) -> bool {
        self.reward == marker && self.option == marker
    }
}

pub const fn is_project_completed(offset: u32, not_completed: u8) -> bool {
    not_completed == 0 && offset == PHASE_COMPLETED
}

pub const fn read_is_current(read_hour: i32, hour: i32) -> bool {
    read_hour <= hour && hour - read_hour < STAGGER_PERIOD
}

pub const fn completion_definition(
    counted: bool,
    is_last_entry: bool,
    entry_date: i32,
    history_stamp: i32,
    completed_project: Option<(u32, i32)>,
) -> Option<u32> {
    if !counted || !is_last_entry {
        return None;
    }
    match completed_project {
        Some((definition, project_stamp)) if project_stamp <= history_stamp && project_stamp >= entry_date => Some(definition),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectCompletion {
    pub date: i32,
    pub owner: u32,
    pub local: u32,
    pub ordinal: u32,
    pub definition: Option<u32>,
}

pub fn collect_completions(
    seen: &mut HashSet<(u32, u32, HistoryEntry)>,
    campaign_start: i32,
    history_stamp: i32,
    owner: u32,
    local: u32,
    entries: &[HistoryEntry],
    completed_project: Option<(u32, i32)>,
    marker: u32,
) -> Vec<ProjectCompletion> {
    let mut out = Vec::new();
    for (at, &entry) in entries.iter().enumerate() {
        if !seen.insert((owner, local, entry)) {
            continue;
        }
        let counted = entry.is_completion(marker) && campaign_start <= entry.date && entry.date <= history_stamp;
        if counted {
            let definition = completion_definition(true, at + 1 == entries.len(), entry.date, history_stamp, completed_project);
            out.push(ProjectCompletion { date: entry.date, owner, local, ordinal: entry.ordinal, definition });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPLETION_MARKER: u32 = 77;

    #[test]
    fn special_project_completions_count_in_campaign_markers_and_name_only_trailing_completed_reads() {
        assert!(is_project_completed(PHASE_COMPLETED, 0));
        assert!(!is_project_completed(PHASE_COMPLETED, 1));
        assert!(read_is_current(100, 123));
        assert!(!read_is_current(100, 124));
        assert!(!read_is_current(105, 100));

        let mut seen = HashSet::new();
        let choice = HistoryEntry { ordinal: 0, reward: 1, option: 2, date: 102 };
        let pre = HistoryEntry { ordinal: 0, reward: COMPLETION_MARKER, option: COMPLETION_MARKER, date: 90 };
        let done = HistoryEntry { ordinal: 1, reward: COMPLETION_MARKER, option: COMPLETION_MARKER, date: 105 };
        assert!(collect_completions(&mut seen, 100, 106, 7, 1, &[pre], Some((42, 106)), COMPLETION_MARKER).is_empty());

        let found = collect_completions(&mut seen, 100, 108, 7, 2, &[choice, done], Some((55, 106)), COMPLETION_MARKER);
        assert_eq!(found, vec![ProjectCompletion { date: 105, owner: 7, local: 2, ordinal: 1, definition: Some(55) }]);
        assert!(collect_completions(&mut seen, 100, 109, 7, 2, &[choice, done], Some((55, 106)), COMPLETION_MARKER).is_empty());

        let mut seen_restarted = HashSet::new();
        let next_choice = HistoryEntry { ordinal: 2, reward: 3, option: 4, date: 107 };
        let unnamed = collect_completions(&mut seen_restarted, 100, 108, 7, 3, &[done, next_choice], Some((55, 108)), COMPLETION_MARKER);
        assert_eq!(unnamed, vec![ProjectCompletion { date: 105, owner: 7, local: 3, ordinal: 1, definition: None }]);

        let stale_project = completion_definition(true, true, 105, 108, Some((55, 104)));
        assert_eq!(stale_project, None);
    }
}
