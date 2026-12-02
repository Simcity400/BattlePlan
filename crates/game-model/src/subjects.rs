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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_starts_filters_cancelled_expired_and_pre_campaign_relations() {
        assert!(relation_active(10, 0, 0, 50));
        assert!(relation_active(10, 20, 0, 19));
        assert!(!relation_active(10, 20, 0, 20));
        assert!(!relation_active(10, 0, 1, 15));
        assert_eq!(relation_end_limit(10, 0), None);
        assert_eq!(relation_end_limit(10, 20), Some(19));

        let mut seen = HashSet::new();
        let starts = subject_starts(
            &mut seen,
            100,
            105,
            [
                SubjectRelation { overlord: 1, subject: 2, start_hour: 90, end_hour: 0, cancel: 0 },
                SubjectRelation { overlord: 1, subject: 3, start_hour: 102, end_hour: 0, cancel: 1 },
                SubjectRelation { overlord: 1, subject: 4, start_hour: 102, end_hour: 105, cancel: 0 },
                SubjectRelation { overlord: 1, subject: 5, start_hour: 104, end_hour: 0, cancel: 0 },
                SubjectRelation { overlord: 1, subject: 5, start_hour: 104, end_hour: 0, cancel: 0 },
            ],
        );
        assert_eq!(starts, vec![SubjectStart { hour: 104, subject: 5, overlord: 1 }]);
        assert_eq!(
            first_starts([("A", "B", 100, 100), ("A", "B", 100, 105), ("A", "C", 99, 100)], 100, 100, 110),
            vec![("A", "B", 100, 100)]
        );
    }
}
