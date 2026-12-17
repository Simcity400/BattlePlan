use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubjectRelation {
    pub overlord: u32,
    pub subject: u32,
    pub start_hour: i32,
    pub end_hour: i32,
    pub cancel: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubjectStart {
    pub hour: i32,
    pub subject: u32,
    pub overlord: u32,
}

pub const fn relation_active(start_hour: i32, end_hour: i32, cancel: u8, hour: i32) -> bool {
    cancel == 0 && (end_hour <= start_hour || hour < end_hour)
}

pub const fn relation_end_limit(start_hour: i32, end_hour: i32) -> Option<i32> {
    if end_hour > start_hour { Some(end_hour.saturating_sub(1)) } else { None }
}

pub fn subject_starts(
    seen: &mut HashSet<(u32, u32, i32)>,
    min_hour: i32,
    hour: i32,
    relations: impl IntoIterator<Item = SubjectRelation>,
) -> Vec<SubjectStart> {
    let mut out = Vec::new();
    for rel in relations {
        if !relation_active(rel.start_hour, rel.end_hour, rel.cancel, hour) || rel.start_hour < min_hour {
            continue;
        }
        if seen.insert((rel.overlord, rel.subject, rel.start_hour)) {
            out.push(SubjectStart { hour: rel.start_hour, subject: rel.subject, overlord: rel.overlord });
        }
    }
    out.sort_unstable();
    out
}

pub fn first_starts<T: Clone + Ord>(
    runs: impl IntoIterator<Item = (T, T, i32, i32)>,
    timeline_first: i32,
    from: i32,
    to: i32,
) -> Vec<(T, T, i32, i32)> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (overlord, subject, start, first) in runs {
        if start < timeline_first || start < from || start > to {
            continue;
        }
        if seen.insert((overlord.clone(), subject.clone(), start)) {
            out.push((overlord, subject, start, first));
        }
    }
    out
}
