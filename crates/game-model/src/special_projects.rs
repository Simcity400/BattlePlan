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

pub(crate) const fn completion_definition(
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
