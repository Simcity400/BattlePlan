use std::collections::HashSet;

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
