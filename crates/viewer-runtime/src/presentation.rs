
use replay_data::BranchId;
use replay_frame::branches::Gap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Continuity {
    Reset,
    Continue,
}

impl Continuity {
    pub fn keeps(self, previous: (BranchId, i32), next: (BranchId, i32)) -> bool {
        self == Self::Continue && previous.0 == next.0 && previous.1 <= next.1
    }
}

#[derive(Clone, Copy)]
pub struct Target {
    pub branch: BranchId,
    pub hour: i32,
    pub seek_sequence: Option<u64>,
}

impl Target {
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnitRestart {
    Keep,
    ViewingCountry,
    All,
}

pub fn unit_restart(
    previous: Option<(BranchId, i32, Option<&str>)>,
    next: (BranchId, i32, Option<&str>),
    sought: bool,
) -> UnitRestart {
    match previous {
        Some((branch, hour, viewing)) if !sought && branch == next.0 && hour <= next.1 => {
            if viewing == next.2 {
                UnitRestart::Keep
            } else {
                UnitRestart::ViewingCountry
            }
        }
        _ => UnitRestart::All,
    }
}

pub fn crosses_gap(gaps: &[Gap], branch: BranchId, from: i32, to: i32) -> bool {
    gaps.iter()
        .any(|gap| gap.branch == branch && gap.last_hour > from && gap.first_hour < to)
}

pub fn continuity(
    previous: Option<(BranchId, i32, Option<&str>)>,
    next: (BranchId, i32, Option<&str>),
    sought: bool,
    gaps: &[Gap],
) -> Continuity {
    match previous {
        Some((branch, hour, viewing))
            if !sought
                && branch == next.0
                && hour <= next.1
                && viewing == next.2
                && !crosses_gap(gaps, branch, hour, next.1) =>
        {
            Continuity::Continue
        }
        _ => Continuity::Reset,
    }
}
